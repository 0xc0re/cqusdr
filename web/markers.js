// The places the owner marked on the map for everyone: what the server keeps, and how they are drawn.
import { cam, project, RAD, upOf } from './map-view.js';
import { toast } from './util.js';

export const KINDS = { repeater: 'Repeater', club: 'Club', tower: 'Tower', home: 'Home', receiver: 'Receiver', place: 'Place' };
const MOST = 2000, APART = 26;  // the same as in crates/server/src/markers.rs; pixels between two of them
const DISC = 11, NAMED = 5000;  // pixels; pixels per radian from which those from files say their name
const COLOR = '#f2efe6', DARK = '#101a1e';
let markers = [], version = null, thinned = [], thinnedFor = '', turn = 0, changed = () => {}, covered = () => false;
/** The one that is being put on the map: its kind and place. */
let draft = null;

export function onMarkers(fn) { changed = fn; }
/** `fn` says of a marker whether something else on the map stands for it now. */
export function coverMarkers(fn) { covered = fn; turn++; }
export const allMarkers = () => markers;
export const isMarked = (m) => markers.includes(m);
export const isPlacing = () => !!draft;
export function setDraft(d) { draft = d && { ...d, up: upOf(d.lat) }; changed(); }

const isLink = (s) => typeof s === 'string' && /^https?:\/\//.test(s);
function take(list) {
  const good = Array.isArray(list) ? list.filter((m) => m && typeof m.name === 'string' && Math.abs(m.lat) <= 90 && Math.abs(m.lon) <= 180).slice(0, MOST) : [];
  // The owner's own go first where there isn't room for all.
  markers = good.sort((a, b) => !!a.from_file_ms - !!b.from_file_ms).map((m) => ({ layer: 'markers', id: m.id, name: m.name, kind: KINDS[m.kind] ? m.kind : 'place', lat: m.lat, lon: m.lon, up: upOf(m.lat), text: String(m.note ?? ''), link: isLink(m.link) ? m.link : '', fromFile: m.from_file_ms ?? 0, wide: 0 }));
  thinnedFor = '';
  turn++;
  changed();
}
/** `now` is the version the station has, or null when it has none. */
export async function loadMarkers(now) {
  if (now === version) return;
  if (!now) { version = now; return void take([]); }
  const mine = turn;
  try {
    const reply = await fetch(`/api/markers?v=${encodeURIComponent(now)}`);
    if (!reply.ok || mine !== turn) return;
    const list = await reply.json();
    if (mine !== turn) return; // changed here meanwhile
    take(list);
    version = now;
  } catch { /* the map works without them, and asks again the next time it is opened */ }
}

async function post(path, body) {
  try {
    const reply = await fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body });
    if (reply.ok) return await reply.json();
    toast(await reply.text() || 'The station did not accept that.');
  } catch { toast('The station can\'t be reached right now.'); }
  return null;
}
/** For the owner. Says what is new, changed or gone; true once it is so. */
export async function changeMarkers(change) {
  const all = await post('/api/markers', JSON.stringify(change));
  if (all) { version = ''; take(all); } else await refreshMarkers();
  return !!all;
}
/** What the station has now, whatever another page did to them. */
export async function refreshMarkers() { version = ''; await loadMarkers('new'); version = ''; }
export async function importMarkers(file) {
  const done = await post('/api/markers/import', file);
  if (done) await refreshMarkers();
  return done;
}
export const written = (m) => ({ name: m.name, kind: m.kind, lat: m.lat, lon: m.lon, note: m.text, link: m.link, ...(m.fromFile && { from_file_ms: m.fromFile }) });

// ---------- drawing ----------
const SHAPES = {
  repeater: 'M0 -1V6M-3 6H3M-3.500 -4.500A5 5 0 0 0 -3.500 1.500M3.500 -4.500A5 5 0 0 1 3.500 1.500M-.8 -1.500H.8',
  club: 'M-2.500 -2.200A1.800 1.800 0 1 1 -2.510 -2.200M2.800 -1.500A1.500 1.500 0 1 1 2.790 -1.500M-6 4.500C-6 .5 1 .5 1 4.500M2.800 1.200C5 1.200 6 2.800 6 4.500',
  tower: 'M0 -6L-3.500 6M0 -6L3.500 6M-1.200 -1.800H1.200L-2.400 2.200H2.400',
  home: 'M-6 0L0 -5.500L6 0M-4 -1.500V5H4V-1.500',
  receiver: 'M-5 2.500V0A5 5 0 0 1 5 0V2.500M-5 1V4.500H-3.200V1ZM5 1V4.500H3.200V1Z',
  place: 'M0 6C-6 -.5 -3.800 -6 0 -6S6 -.5 0 6ZM0 -3.200A1.200 1.200 0 1 1 -.01 -3.200',
};
const pictures = new Map(); // one for each kind
let picturesFor = 0;
function picture(kind, dense) {
  if (dense !== picturesFor) { pictures.clear(); picturesFor = dense; }
  let made = pictures.get(kind);
  if (made) return made;
  const c = (made = document.createElement('canvas')).getContext('2d');
  made.width = made.height = Math.ceil((DISC + 1) * 2 * dense);
  c.scale(dense, dense);
  c.translate(DISC + 1, DISC + 1);
  c.beginPath(); c.arc(0, 0, DISC - .5, 0, 7);
  c.fillStyle = DARK; c.fill();
  c.strokeStyle = COLOR; c.lineWidth = 1; c.globalAlpha = .55; c.stroke();
  c.globalAlpha = 1; c.lineWidth = 1.4; c.lineCap = c.lineJoin = 'round';
  c.stroke(new Path2D(SHAPES[kind]));
  pictures.set(kind, made);
  return made;
}
const doubled = (R) => Math.round(Math.log2(R) * 2);
const cellAt = (step) => { const cell = APART / 2 ** (step / 2); return (m) => `${Math.floor(m.lon * RAD / cell)} ${Math.floor(m.up / cell)}`; };
/** All that share a place even from closest by, as repeaters on one tower do: only the first shows. */
export function together(m) { const at = cellAt(doubled(cam.most)), here = at(m); return markers.filter((o) => at(o) === here && !covered(o)); }
/** No two on the same place of the screen. Which ones show depends on the zoom alone, so that none
 *  comes and goes while the map is moved. */
function thin() {
  const step = doubled(cam.flat < 1 ? cam.R : cam.M), key = `${step} ${turn}`;
  if (key === thinnedFor) return thinned;
  thinnedFor = key;
  const place = cellAt(step), taken = new Set();
  thinned = markers.filter((m) => { if (covered(m)) return false; const at = place(m); return !taken.has(at) && taken.add(at); });
  return thinned;
}
/** Draws them and gives where each is. `close` says that it can tell its name. */
export function drawMarkers(c, chosen, dense) {
  const spots = [], all = thin(), full = DISC + 1;
  const one = (m) => {
    // From afar what the owner put there stands out from long lists.
    const small = m.fromFile ? .5 : .75, r = full * (small + (1 - small) * cam.flat), p = project(m.lon, m.lat, m.up);
    if (!p.on || p.x < -60 || p.y < -30 || p.x > cam.W + 30 || p.y > cam.H + 30) return null;
    c.drawImage(picture(m.kind, dense), p.x - r, p.y - r, r * 2, r * 2);
    return p;
  };
  // The first are the most important, so they lie on top.
  for (let n = all.length - 1; n >= 0; n--) {
    const m = all[n], p = one(m);
    if (p) spots.push({ x: p.x, y: p.y, item: m, close: cam.flat === 1 && (!m.fromFile || cam.M > NAMED) });
  }
  if (chosen?.layer === 'markers' && isMarked(chosen) && !all.includes(chosen) && !covered(chosen)) { const p = one(chosen); if (p) spots.push({ x: p.x, y: p.y, item: chosen, close: true }); }
  const p = draft && one(draft);
  if (p) { c.strokeStyle = '#ffec96'; c.lineWidth = 2; c.beginPath(); c.arc(p.x, p.y, full + 3, 0, 7); c.stroke(); }
  return spots;
}
