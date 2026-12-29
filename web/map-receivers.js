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
import { redrawWindows, selected } from './receivers.js';
import { bring, lifted } from './sheet.js';
import { hasElsewhere, isOwner, station } from './state.js';
import { likewise } from './together.js';
import { $, clamp, el, FONT, lying, mhz, say, small, text, toast } from './util.js';

const MINUTE = 60_000, HOUR = 60 * MINUTE, DAY = 24 * HOUR;
const MOST = 3000, NEARBY = 3000;    // places taken from an answer; kilometers
const APART = 17, TOUCHING = 9;      // pixels between two rings, and at the closest zoom, where all have to show
const RING = 3.4, NAMED = 7000;      // pixels; pixels per radian from which they say their names
const PATIENCE = 120_000;            // milliseconds. The server waits for the lists and gives up before that
const REST = 2 * MINUTE, LONG = MINUTE; // until one may be tried again, and until the old one may be left by hand
const KINDS = { kiwisdr: { name: 'KiwiSDR', list: 'linkfanel' }, openwebrx: { name: 'OpenWebRX', list: 'receiverbook' } };
const WAYS = { beside: 'Ours on the left, this one on the right.', best: 'With ours: whichever is clearer now.', blend: 'With ours: made into one.' };
const number = (n) => n.toLocaleString('en');

let every = [], places = [], byId = new Map(), order = [], lists = [], turn = 0; // of the last answer, in the order of "Next"
let band = null, busy = null, failed = null; // the band they are for, the question that is on its way, and what to say of the last if it came to nothing
let onlyNow = false; // whether only those are shown that are on this band for sure
let hooks = { choose() {}, fly() {}, redraw() {} };
const mayPick = hasElsewhere;
export const isShown = () => mayPick() && shown('receivers');
export const isPlace = (p) => isShown() && byId.get(p.id) === p;
export const countPlaces = () => places.length;

// ---------- the lists ----------
const isText = (s) => typeof s === 'string', isCount = (n) => Number.isInteger(n) && n >= 0;
/** Everything the server says is checked again: it comes from strangers. */
function readPlace(p) {
  if (!p || !/^at:[0-9a-f]{16}$/.test(p.id) || !Object.hasOwn(KINDS, p.kind) || !isText(p.host) || !/^[a-z0-9.:-]{1,253}$/i.test(p.host) || !Number.isInteger(p.port) || p.port < 1 || p.port > 65535) return null;
  if (!Number.isFinite(p.lat) || !Number.isFinite(p.lon) || Math.abs(p.lat) > 90 || Math.abs(p.lon) > 180) return null;
  const { id, kind, lat, lon, host, port } = p, secure = p.secure === true, counted = isCount(p.free) && isCount(p.most) && p.most > 0;
  const address = `${secure ? 'https://' : ''}${host.includes(':') ? `[${host}]` : host}${port === (secure ? 443 : 80) ? '' : `:${port}`}`;
  return {
    layer: 'receivers', id, kind, lat, lon, host, port, secure, address, link: `${secure ? '' : 'http://'}${address}/`, name: (isText(p.name) && p.name.trim().slice(0, 60)) || host,
    free: counted ? p.free : null, most: counted ? p.most : null, note: isText(p.note) ? p.note.trim().slice(0, 120) : '', kept: p.kept === true, onBand: typeof p.on_band === 'boolean' ? p.on_band : null, up: upOf(lat), wide: 0,
  };
}
function readList(l, now, at) {
  const good = l && isText(l.name) && isText(l.link) && /^https?:\/\//.test(l.link);
  return good ? [{
    id: l.id, name: l.name.slice(0, 40), link: l.link, state: l.state, since: Number.isFinite(l.at_ms) ? at - Math.max(0, now - l.at_ms) : null,
    why: isText(l.why) ? l.why.slice(0, 120) : '', again: Number.isFinite(l.again_ms) ? at + l.again_ms - now : null,
  }] : [];
}
const ageOf = (list) => list?.since == null ? Infinity : performance.now() - list.since;
const ageFor = (p) => ageOf(lists.find((l) => l.id === KINDS[p.kind].list));

/** Ask the server for the receivers of our band. */
async function ask() {
  const now = station.band && { lo: station.band.lo, hi: station.band.hi, name: station.band.name };
  if (!now || !mayPick() || busy && isSame(busy, now)) return;
  const mine = busy = now;
  let reply = null, why = '';
  fillLine();
  loadPlaces(); // for the names the owner gave them, and which are on the list
  try {
    const answer = await fetch('/api/elsewhere/map', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ low_hz: now.lo * 1000, high_hz: now.hi * 1000 }), signal: AbortSignal.timeout(PATIENCE) });
    if (answer.ok) reply = await answer.json(); else why = `This station answered HTTP ${answer.status}.`;
  } catch (e) { why = causeOf(e); }
  if (busy !== mine) return;
  busy = null;
  if (!mayPick()) return;
  const at = performance.now(), told = Array.isArray(reply?.lists) ? reply.lists.slice(0, 4).flatMap((l) => readList(l, reply.now_ms, at)) : [];
  failed = told.some((l) => l.since != null) ? null : () => why ? [why] : told.length ? sources(told) : [UNREADABLE];
  // What there is stays when nothing better came for the same band.
  if (failed && every.length && isSame(band, now)) failed = null; else take(failed ? [] : reply.places, told, now);
  fillLine();
  say(`${line.firstChild.firstChild.textContent}. ${line.firstChild.lastChild.textContent}`);
}
const UNREADABLE = 'This station\'s answer can\'t be read.';
const causeOf = (e) => e.name === 'TimeoutError' ? `This station didn't answer within ${PATIENCE / 1000} s.` : e instanceof SyntaxError ? UNREADABLE : 'No connection to this station.';
const isSame = (a, b) => a.lo === b.lo && a.hi === b.hi;
function take(all, told, now) {
  const open = chosen()?.layer === 'receivers' ? chosen().id : null;
  const good = new Map((Array.isArray(all) ? all.slice(0, MOST) : []).map(readPlace).filter(Boolean).map((p) => [p.id, p]));
  lists = told;
  band = now;
  every = [...good.values()];
  if (home.grid) for (const p of every) p.km = kilometers(home, p);
  every.sort((a, b) => home.grid && a.km - b.km || a.name.localeCompare(b.name));
  sift();
  if (open) hooks.choose(byId.get(open) ?? null);
}
/** Leave out those that may be on another band, or show all again. */
export function showOnlyNow(on) {
  const open = chosen();
  onlyNow = on;
  sift();
  if (open?.layer === 'receivers' && !byId.has(open.id)) hooks.choose(null);
  fillLine();
  say(line.firstChild.firstChild.textContent);
}
export const isOnlyNow = () => onlyNow;
/** What is shown of them. Those that are heard now stay. */
function sift() {
  places = onlyNow ? every.filter((p) => p.onBand || useOf(p, selected)) : every;
  byId = new Map(places.map((p) => [p.id, p]));
  changed();
}
function changed() { turn++; unitsFor = 0; coverMarkers(isCovered); hooks.redraw(); }
/** The same receiver as a marker of the owner's would only be there twice. */
const isCovered = (m) => isShown() && m.kind === 'receiver' && places.some((p) => Math.abs(p.lat - m.lat) < .01 && kilometers(p, m) < 1);
function forget() {
  [every, places, byId, order, lists, band, busy, failed] = [[], [], new Map(), [], [], null, null, null];
  changed();
}
/** The layer is switched on or off by hand. */
export function showReceivers(on) {
  show('receivers', on);
  if (on) ask(); else if (chosen()?.layer === 'receivers') hooks.choose(null);
  changed();
  fillLine();
}

// ---------- which of them have a ring at this zoom ----------
let units = [], unitsFor = 0, rings = [], ringsFor = '', drawn = [];
/** Put together what lies nearer to each other than `apart`. The first ones of `all` stay where they are. */
function gather(all, apart, at) {
  const cells = new Map(), out = [], key = (x, y, z) => x * 73856093 ^ y * 19349663 ^ z * 83492791;
  for (const one of all) {
    const [x, y, z] = at(one), i = Math.floor(x / apart), j = Math.floor(y / apart), k = Math.floor(z / apart);
    let best = null, least = apart;
    for (let a = i - 1; a <= i + 1; a++) for (let b = j - 1; b <= j + 1; b++) for (let c = k - 1; c <= k + 1; c++) {
      for (const g of cells.get(key(a, b, c)) ?? []) { const far = Math.hypot(g.x - x, g.y - y, g.z - z); if (far < least) { least = far; best = g; } }
    }
    if (best) { best.all.push(one); continue; }
    const g = { x, y, z, all: [one] }, there = cells.get(key(i, j, k));
    out.push(g);
    if (there) there.push(g); else cells.set(key(i, j, k), [g]);
  }
  return out;
}
/** On the flat map, in pixels at a scale. Its seam lies where no receiver is, so that neighbors stay neighbors. */
const flatAt = (p, scale) => [(p.lon < -169 ? p.lon + 360 : p.lon) * RAD * scale, p.up * scale, 0];
const ballAt = (p, scale) => (p.ball ??= ballOf(p.lon, p.lat).slice(0, 3)).map((v) => v * scale);
/** Those that not even the closest zoom parts are one unit, wherever they are drawn. */
function unite() {
  if (unitsFor === cam.most) return;
  unitsFor = cam.most;
  units = gather(places, TOUCHING, (p) => flatAt(p, cam.most)).map((g) => g.all);
  for (const all of units) for (const p of all) p.mates = all;
  order = units.flat();
  turn++;
}
/** The rings of this zoom. They depend on nothing else, so none comes and goes while the map is moved. */
function thin(item, heard) {
  unite();
  const flat = cam.flat >= .5, scale = flat ? cam.M : cam.R, step = Math.floor(Math.log2(scale) * 2 + 1e-6), closest = cam.flat === 1 && cam.M > cam.most * .97;
  const key = `${turn} ${flat} ${closest || step} ${item?.id} ${[...heard.keys()]}`;
  if (key === ringsFor) return rings;
  ringsFor = key;
  const front = (all) => all.includes(item) ? item : all.find((p) => heard.has(siteOf(p))) ?? all[0], quantum = 2 ** (step / 2);
  const all = units.map((unit) => ({ unit, item: front(unit) })), first = (u) => u.item === item ? 0 : heard.has(siteOf(u.item)) ? 1 : 2;
  const sorted = item || heard.size ? all.sort((a, b) => first(a) - first(b)) : all;
  const groups = closest ? sorted.map((u) => ({ all: [u] })) : gather(sorted, APART, (u) => flat ? flatAt(u.item, quantum) : ballAt(u.item, quantum));
  rings = groups.map((g) => ({ item: g.all[0].item, units: g.all.map((u) => u.unit), n: g.all.reduce((n, u) => n + u.unit.length, 0) }));
  return rings;
}
/** Where to look so that what shares a ring parts, or nothing if it never does. `M` is the scale of the flat map. */
export function partsAt({ units: all }) {
  if (all.length < 2) return null;
  const [{ lon: lon0, up: up0 }] = all[0], at = all.map(([p]) => [wrap(p.lon - lon0) * RAD, p.up - up0]); // the short way, also over the edge of the map
  const [xs, ys] = [0, 1].map((n) => at.map((p) => p[n])), wide = Math.max(...xs) - Math.min(...xs), high = Math.max(...ys) - Math.min(...ys);
  // Rings are chosen in steps of the zoom, so this is more than they have to be apart.
  const part = APART * 1.5 / Math.max(...at.map(([x, y]) => Math.hypot(x, y)), 1e-9), fill = Math.min((cam.W - cam.left) / Math.max(wide, 1e-9), cam.H / Math.max(high, 1e-9)) * .4;
  const up = up0 + (Math.max(...ys) + Math.min(...ys)) / 2, lon = wrap(lon0 + (Math.max(...xs) + Math.min(...xs)) / 2 / RAD);
  return { lon, lat: Math.atan(Math.sinh(up)) / RAD, M: Math.min(cam.most, Math.max(part, fill)) };
}

/** Where its number stands: above at the right, or at another corner if another ring is there. */
function cornerFor({ x, y, ring }, isChosen) {
  const w = 6 * String(ring.n).length, out = isChosen ? 9 : 5, high = isChosen ? 10 : 6, corners = [[out, -high], [-out - w, -high], [out, high], [-out - w, high]];
  const isFree = ([a, b]) => !drawn.some((o) => o.ring !== ring && o.x > x + a - 5 && o.x < x + a + w + 5 && Math.abs(o.y - y - b) < 10);
  return corners.find(isFree) ?? corners[0];
}
const isFull = (p) => p.free === 0 && ageFor(p) <= HOUR, isFaint = (p) => p.never || isFull(p);
/** Draws them and gives where each is, to be clicked on. */
export function drawReceivers(c, item) {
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
    if (corner) { c.fillStyle = '#e9efe9'; c.fillText(ring.n, x + corner[0], y + corner[1]); }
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
export const ringsNow = () => drawn.map(({ x, y, item, ring }) => ({ x, y, id: item.id, n: ring.n, parts: ring.units.length }));
/** In a few words, for whoever points at a ring. */
export const hintOf = ({ item: p, ring }) => ring.units.length > 1 ? [`${ring.n} receivers`, 'zoom in to part them'] : [nameOf(p), [KINDS[p.kind].name, whereFrom(p), ring.n > 1 ? `one of ${ring.n} here` : ''].filter(Boolean).join(', ')];
const nameOf = (p) => listed(p)?.name || p.name;

// ---------- the line under the map ----------
const line = el('div'), act = text('button', '');
line.id = 'rxline';
line.hidden = true;
line.append(el('div'), act);
line.firstChild.append(el('b'), el('span'));
let lineIs = '', tall = 0;
function howLong(ms) {
  const [n, unit] = ms < MINUTE ? [0] : ms < 90 * MINUTE ? [Math.round(ms / MINUTE), 'minute'] : ms < 36 * HOUR ? [Math.round(ms / HOUR), 'hour'] : [Math.round(ms / DAY), 'day'];
  return n ? `${n} ${unit}${n === 1 ? '' : 's'}` : 'less than a minute';
}
/** In words like those for a receiver. */
function nextTry(l) {
  const s = l.again == null ? 0 : (l.again - performance.now()) / 1000;
  return s <= 0 ? '' : ` Next attempt possible in ${s < 6000 ? `${Math.ceil(s / 60)} min` : `${Math.ceil(s / 3600)} h`}.`;
}
/** Where the receivers are from. A list is in there as itself, to become a link. */
function sources(all = lists) {
  const old = (l) => `${howLong(ageOf(l))} old`, late = all.filter((l) => l.state === 'old' && l.since != null), good = all.filter((l) => !['old', 'never'].includes(l.state) && l.since != null);
  const out = late.map((l) => [l, `${l.why ? `: ${l.why}` : ' can\'t be asked for a new list yet'}, so that list is ${old(l)}.${nextTry(l)}`]);
  if (good.length) out.push([...(late.length ? [] : ['From ']), ...good.flatMap((l, i) => [...(i ? [', and '] : []), l, `, ${old(l)}`])]);
  for (const l of all) {
    if (l.state === 'never') out.push([l, ` is on ${isOwner() ? 'your' : 'this station\'s'} list “Never use”, so it isn't asked.${l.since == null ? '' : ` That list is ${old(l)}.`}`]);
    else if (l.since == null) out.push([`The list from `, l, `${l.state === 'later' ? ` can't be asked for yet${l.why && '. Last time'}` : ' didn\'t come'}${l.why && `: ${l.why}`}.${nextTry(l)}`]);
  }
  return out.flatMap((s, i) => i ? [out[i - 1].at(-1).endsWith('.') ? ' ' : '. ', ...s] : s);
}
const hasMoved = () => !!band && !!station.band && !isSame(band, station.band);
/** What the line says, and what its button does. */
function lineNow() {
  if (busy) return ['Getting the lists of receivers…', []];
  if (hasMoved()) return [`These receivers are for ${band.name}`, [`${isOwner() ? 'Your' : 'The'} radio is on ${station.band.name} now.`], `Get ${station.band.name}`, ask];
  if (failed || !band) return ['The lists of receivers didn\'t come.', [...(failed ? [...failed(), ' '] : []), isOwner() ? 'Those you kept are under Elsewhere in a receiver\'s window.' : 'Those the owner shares are under Elsewhere in a receiver\'s window.'], 'Try again', ask];
  if (!every.length) return [`No receivers for ${band.name} are on the lists.`, sources()];
  const near = home.grid ? places.filter((p) => p.km <= NEARBY).length : 0, count = onlyNow ? `${number(places.length)} of ${number(every.length)} are on ${band.name} for sure` : `${number(places.length)} receiver${places.length === 1 ? '' : 's'} for ${band.name}`;
  if (!home.grid || !places.length) return [count, sources()];
  return [`${count}, ${near ? number(near) : 'none'} within ${number(NEARBY)} km`, sources(), 'Nearest', () => { unite(); go(order[0]); card.focus({ preventScroll: true }); }];
}
export function fillLine() {
  writeLine();
  // Windows leave as much room as it takes.
  if (tall !== line.offsetHeight) { tall = line.offsetHeight; redrawWindows(); }
}
function writeLine() {
  hide(line, !isShown());
  hide($('dayline'), !line.hidden);
  if (line.hidden) return;
  // Then a low phone leaves out where they are from, for the sake of the map.
  line.classList.toggle('good', !busy && !hasMoved() && !failed && !!places.length && lists.every((l) => l.state === 'good'));
  const [what, from, name, press] = lineNow(), key = JSON.stringify([what, from.map((f) => f.name ?? f), name, onlyNow, every.length]);
  if (key === lineIs) return;
  lineIs = key;
  const [first, second] = line.firstChild.children;
  first.textContent = joined(what);
  second.replaceChildren(...from.map((f) => { if (isText(f)) return f; const a = text('a', f.name); Object.assign(a, { href: f.link, target: '_blank', rel: 'noopener noreferrer' }); return a; }));
  second.hidden = !from.length;
  act.hidden = !name;
  act.textContent = name ?? '';
  act.onclick = press ?? null;
}

// ---------- the card ----------
export const card = el('section');
const name = el('b'), kind = el('small'), where = el('small'), exact = el('small'), about = el('p'), mine = el('div', 'for'), first = el('p', 'now'), second = el('p', 'soft'), two = el('div', 'two'), why = el('p', 'soft why'), facts = el('div', 'facts'), foot = el('footer');
const buttons = Object.fromEntries([['with', 'With ours', 'go'], ['only', 'Instead of ours'], ['off', 'Turn off'], ['keep', 'Keep'], ['again', 'Try again'], ['trade', '']].map(([id, words, cls = '']) => { const b = text('button', words, cls); b.dataset.id = id; return [id, b]; }));
const page = text('a', 'Open its page'), next = text('button', 'Next');
let toldAs = '';
const hide = (e, is) => { if (e.hidden !== is) e.hidden = is; };
/** A number and its unit stay on one line. */
const joined = (words) => words.replace(/(\d) (m|cm|km|MHz|dB)\b/g, '$1\u00a0$2');
const put = (e, all) => { const words = all && joined(all); hide(e, !words); if (e.textContent !== words) e.textContent = words; };

export function setupReceivers(all) {
  hooks = all;
  card.id = 'rx';
  card.hidden = true;
  card.tabIndex = -1;
  card.setAttribute('aria-label', 'A receiver elsewhere');
  const head = el('header'), shut = text('button', '×', 'cl');
  shut.setAttribute('aria-label', 'Close');
  shut.onclick = () => { hooks.choose(null); $('world').focus({ preventScroll: true }); };
  head.append(name, shut);
  mine.append(el('i'), el('span'));
  two.append(...Object.values(buttons));
  Object.assign(page, { target: '_blank', rel: 'noopener noreferrer' });
  foot.append(page, next);
  facts.append(kind, where, exact, about);
  card.append(head, facts, mine, first, second, two, why, foot);
  const press = (only) => { const p = chosen(), l = selected; if (l.replaying) { endReplay(l); l.replaying = 0; } asked.set(p.id, only); usePlace(l, p, only).then(refill); refill(); };
  buttons.with.onclick = () => press(false);
  buttons.only.onclick = () => press(true);
  buttons.again.onclick = () => press(asked.get(chosen().id) ?? false);
  buttons.off.onclick = () => { const u = useOf(chosen(), selected); if (u) leavePlace(u.l, u.id); refill(); };
  buttons.trade.onclick = () => { const u = useOf(chosen(), selected); if (u?.old) trade(u.l); refill(); };
  buttons.keep.onclick = () => keep(chosen());
  next.onclick = () => go(order[(order.indexOf(chosen()) + 1) % order.length]);
  // The next answer leaves them out. Until then they are shown as what they are.
  onNever((hosts) => { for (const p of places) p.never = hosts.some((h) => p.host === h || p.host.endsWith(`.${h}`)); refill(); });
  onCard((p) => p && !card.hidden && chosen()?.id === p.id, refill);
  return [card, line];
}
const asked = new Map(); // how each was asked for, for "Try again"
function refill() { if (chosen()?.layer === 'receivers') fillCard(); hooks.redraw(); }
function go(p) { hooks.choose(p); hooks.fly(p); }
async function keep(p) {
  if (!aboutPlaces()) await loadPlaces();
  if (!aboutPlaces()) return toast('Your list of other receivers didn\'t come. Try again.');
  const most = aboutPlaces().most ?? 20, { host, port, secure } = p, one = { id: '', name: nameOf(p), kind: p.kind, host, port, ...(secure && { secure }) };
  if (listed(p)) return refill();
  if (allPlaces().length >= most) return toast(`There is room for ${most}. Remove one first.`);
  // It is public already, so visitors go on seeing it on their map.
  changePlaces((all) => all.some((o) => siteOf(o) === siteOf(one)) ? all : [...all, one], `${one.name} is on your list now.`, { back: (was, now) => (all) => likewise(now, was, all) }).then((done) => { refill(); if (done) shareSite(one); });
  refill();
}

/** What is in the way of hearing it, if anything is. */
function whyNot(p) {
  const l = selected;
  if (p.never) return 'Its address is on this station\'s list “Never use”.';
  if (hasMoved()) return `Get the receivers for ${station.band.name} first.`;
  if (!l || !fits(l)) return 'Open a receiver on USB, LSB, AM or SAM first.';
  if (!l.running) return 'This station\'s radio isn\'t running right now.';
  const others = staying(l).length;
  if (others >= mostAtOnce()) return `This receiver has ${['no', 'one', 'two', 'three'][others] ?? others} other place${others === 1 ? '' : 's'} already. Leave one first.`;
  if (taped(l.rid) != null) return 'Stop the recording first. Only what this station hears can be recorded.';
  return isLive() ? '' : 'Go back to live first. Other places can only be heard live.';
}
/** What is known of it before anybody asks it. */
function aboutPlace(p) {
  if (p.kind === 'openwebrx') return p.onBand ? `Is on ${band.name}, as far as this station knows.` : p.onBand === false ? 'Was on another band when this station last looked.' : `Has ${band.name}, but may be on another band now.`;
  const age = ageFor(p), note = p.note && `${p.note}${/[.!?]$/.test(p.note) ? '' : '.'}`;
  if (p.free == null || age > DAY) return note;
  if (isFull(p)) return `${p.most === 1 ? 'Its only place was' : `All ${p.most} places were`} taken ${howLong(age)} ago.`;
  return `${p.free} of ${p.most} place${p.most === 1 ? '' : 's'} free ${howLong(age)} ago. ${note}`.trim();
}
/** Coordinates are what the owner of the receiver wrote, and often rounded. */
function howExact({ lat, lon }) {
  const digits = Math.max(...[lat, lon].map((v) => String(v).split('.')[1]?.length ?? 0));
  return digits > 2 ? '' : `About here: coordinates rounded to ${['1', '0.1', '0.01'][digits]}°, ${['100 km', '10 km', '1 km'][digits]}.`;
}
/** How it goes with one that was asked for, in two lines. */
function goes({ wish, now, heard, id }) {
  const words = wordsOf(now, wish), going = heard ? `You go on hearing ${heard}` : 'You hear ours', more = now.why ? `${now.why} ` : '';
  const head = words[0].toUpperCase() + words.slice(1);
  if (now.state === 'connecting') return [head, `${more}${going} until it plays.`];
  if (now.state === 'waiting') return [head, now.why ?? ''];
  if (wish.only === id) return [head, 'Instead of ours. The waterfall is still ours.'];
  if (now.state === 'lining_up') return [head, now.why ? `${more}${going} until then.` : `${going} until somebody is heard at both places.`];
  if (now.state !== 'ready') return [head, more.trim()];
  return [head, wish.only ? `You hear only ${wish.only === 'ours' ? 'ours' : heard ?? 'another place'} now.` : WAYS[wish.play] ?? ''];
}
/** Only words change, so a button is never replaced under a finger. */
export function fillCard() {
  const p = chosen(), use = useOf(p, selected), end = !use && endOf(p), mates = p.mates ?? [p], away = whereFrom(p);
  const l = use?.l ?? selected, no = use ? '' : whyNot(p), full = !use && !end && !p.never && isFull(p), waits = !!end && performance.now() - end.at < REST;
  put(name, nameOf(p));
  put(kind, [KINDS[p.kind].name, away && (away.startsWith('near') ? away : `${away} of this station`)].filter(Boolean).join(', '));
  put(where, p.address);
  put(exact, [mates.length > 1 ? `${mates.indexOf(p) + 1} of ${mates.length} here.` : '', howExact(p)].filter(Boolean).join(' '));
  put(about, use || end ? '' : aboutPlace(p));
  hide(mine, !!end || !l || !fits(l));
  if (!mine.hidden) { mine.style.setProperty('--c', l.color); put(mine.firstChild, l.id); put(mine.lastChild, `For ${mhz(l.f)} MHz ${l.mode}`); }
  const [one, other] = use ? goes(use) : end ? [end.why, stillHeard(selected ?? {}).replace(/^You still/, 'We left it. You still').replace(/^You hear/, 'We left it, and you hear')] : ['', ''];
  put(first, one);
  put(second, other);
  const onList = !!listed(p), slow = !!use?.old && use.now.state === 'lining_up' && performance.now() - use.since > LONG;
  for (const id of ['with', 'only', 'again']) buttons[id].disabled = !!no || full;
  buttons.keep.textContent = onList ? 'On your list' : 'Keep';
  buttons.keep.disabled = onList;
  if (slow) buttons.trade.textContent = `Leave ${use.old}`;
  const there = Object.values(buttons).filter((b) => ({ with: !use && !end, only: !use && !end, off: use, keep: use && isOwner(), again: end && !waits, trade: slow })[b.dataset.id]), held = document.activeElement;
  hide(two, !there.length);
  for (const b of there) hide(b, false);
  // The keyboard doesn't fall out of the card with a button that goes, so it is given on before that.
  if (two.contains(held) && (!there.includes(held) || held.disabled)) (there.find((b) => !b.disabled) ?? card).focus({ preventScroll: true });
  for (const b of Object.values(buttons)) if (!there.includes(b)) hide(b, true);
  card.classList.toggle('asked', !!use || !!end);
  put(why, two.hidden || full && !hasMoved() ? '' : no);
  if (page.title !== p.link) Object.assign(page, { href: p.link, title: p.link });
  hide(next, order.length < 2);
  const state = use ? `${p.id} ${use.now.state} ${one.replace(/^\d+ dB,? ?/, '')}` : end ? `${p.id} ${end.why}` : p.id;
  if (state !== toldAs) { toldAs = state; say([...card.children].filter((e) => !e.hidden && e !== two && e !== foot).map((e) => e === card.firstChild ? name.textContent : e.textContent).join('. ')); }
}
/** Open the card about a place, or close it with null. */
export function openCard(p) {
  card.hidden = !p;
  line.style.visibility = '';
  if (!p) return void (toldAs = '');
  const end = endOf(p);
  if (end && performance.now() - end.at > REST) forgetEnd(p);
  if (isLow() && lifted() > 0) bring(selected);
  fillCard();
  lay();
}
/** A phone has a place of its own for the card: at the bottom, or at the left when it is held sideways. */
function lay() { card.classList.toggle('low', isLow()); card.classList.toggle('side', isSide()); }
let height = 0;
/** After the card was put where it belongs, with its place on the map at `at`: nothing else is half under it, and it doesn't grow over its place. */
export function cardIsAt(at) {
  lay();
  const box = card.getBoundingClientRect(), old = line.getBoundingClientRect(), grew = card.offsetHeight - height;
  line.style.visibility = box.left < old.right && old.left < box.right && box.bottom > old.top && box.top < old.bottom ? 'hidden' : '';
  height = card.offsetHeight;
  if (isLow() && at && grew > 0 && at.y > card.offsetTop - 12 && at.y < card.offsetTop + grew) hooks.fly(chosen());
}
const isLow = () => small.matches && !lying.matches, isSide = () => lying.matches;
export const hasPlace = () => isLow() || isSide();
/** Where on the map a place is seen best, with the card open. */
export function clearSpot() {
  if (!hasPlace() || card.hidden) return { x: cam.x, y: cam.y };
  const all = $('globe').getBoundingClientRect(), bar = $('mapbar'), top = bar.checkVisibility({ visibilityProperty: true }) ? bar.getBoundingClientRect().bottom - all.top : 0, box = card.getBoundingClientRect();
  if (isSide()) {
    // The globe may be smaller than what is free, and only its middle can be turned to any place.
    const right = box.right - all.left, x = cam.flat < 1 ? Math.min(right + 36, cam.x + cam.R * .8) : Math.min((right + cam.W) / 2, cam.W - 20), high = cam.flat < 1 ? Math.sqrt(Math.max(0, (cam.R * .9) ** 2 - (x - cam.x) ** 2)) : cam.H;
    return { x, y: clamp((top + cam.H) / 2, cam.y - high, cam.y + high) };
  }
  const bottom = box.top - all.top;
  return { x: cam.x, y: clamp((top + bottom) / 2, 20, cam.H - 20) };
}
