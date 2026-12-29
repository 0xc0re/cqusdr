// Who the station heard in the last day, on every band and also before this page was opened: what
// /api/heard tells, kept up with what is decoded meanwhile. crates/server/src/heard.rs says what it holds.
import { live } from './clock.js';
import { onContact } from './heard.js';
import { kilometers } from './map-items.js';
import { station as home } from './map-data.js';
import { station } from './state.js';

export const HOUR = 3600_000, DAY = 24 * HOUR;
const PART = 900, AGAIN = 60_000, SOON = 10_000; // seconds; milliseconds between questions, and after one that failed
const MOST = 20_000; // records, as many as the station has
const GAP = 30_000; // milliseconds; a pause this short is none
const CLEAR_DB = -15; // what is weaker and came only once may be noise that looked like a message
const demo = new URLSearchParams(location.search).has('demo');
/** One for each station, band, decoder and quarter of an hour. */
let records = new Map();
/** Where each station said last that it is. */
const places = new Map();
/** When some radio listened to a band: its name, and from when until when. One after the other for each band. */
let times = [];
export const listened = () => times;
export const contacts = () => records.values();
let volume = null, upTo = 0, askedAt = -Infinity, asking = false, turn = 0;
const listeners = [];
/** Goes up with every change. */
export let version = 0;
/** `fn` gets the records that are new or changed, or null when everything is to be forgotten. */
export function onDay(fn) { listeners.push(fn); }
/** What was made from the records goes with them, or it would keep those that are gone until somebody looks again. */
function changed() { version++; byCall = new Map(); indexed = -1; }
const tell = (news) => { changed(); for (const fn of listeners) fn(news); };

/** Ask the station what is new, once a minute at most. The first time that is the whole day. */
export async function learnDay() {
  const now = performance.now(), mine = turn;
  if (asking || now - askedAt < AGAIN) return;
  asking = true;
  askedAt = now;
  try {
    if (demo) return void (upTo || take((await import('./demo.js')).demoDay()));
    const reply = await fetch(upTo ? `/api/heard?since=${upTo - PART}` : '/api/heard');
    if (!reply.ok) throw new Error(reply.status);
    const told = await reply.json();
    if (mine === turn) take(told);
  } catch { if (mine === turn) askedAt = now - AGAIN + SOON; } finally { asking = false; }
}
/** Start over, for someone who may see more or less than before. */
export function forgetDay() {
  turn++;
  records.clear();
  places.clear();
  times = [];
  volume = null;
  upTo = 0;
  askedAt = -Infinity;
  tell(null);
}
function take(told) {
  if (volume != null && volume !== told.volume) { forgetDay(); return void setTimeout(learnDay); }
  volume = told.volume;
  upTo = told.now;
  const names = told.bands.map(([, name]) => name), oldest = told.now * 1000 - DAY, news = [];
  // The owner may have kept a band for themselves meanwhile.
  const gone = (r) => !r.ours && !names.includes(r.band), fewer = [...records.values()].some(gone);
  for (const [key, r] of records) if (r.last < oldest || gone(r)) records.delete(key);
  if (fewer) { places.clear(); for (const r of records.values()) settle(r); }
  for (const [call, { last }] of places) if (last < oldest) places.delete(call);
  for (const [first, long, band, decoder, hz, call, times, snr, place] of told.heard) {
    const from = (told.since + first) * 1000;
    const r = { call, band: names[band], decoder: told.decoders[decoder], f: hz / 1000, first: from, last: from + long * 1000, times, snr, place: place && { lat: place[0], lon: place[1], radius: place[2] } };
    if (r.last < oldest) continue;
    records.set(keyOf(r), r);
    settle(r);
    news.push(r);
  }
  addTimes(told, names, oldest);
  if (fewer) tell(null);
  tell(fewer ? [...records.values()] : news);
}
/** What an answer says of the time since it was asked for replaces what was known of that. */
function addTimes({ on, since }, names, oldest) {
  const from0 = since * 1000, all = times.filter((t) => names.includes(t.band) && t.from < from0).map((t) => ({ ...t, to: Math.min(t.to, from0) }));
  for (const [from, to, , band] of on ?? []) if (names[band] != null && to >= from) all.push({ band: names[band], from: from0 + from * 1000, to: from0 + to * 1000 });
  all.sort((a, b) => a.from - b.from);
  times = [];
  const last = new Map();
  for (const t of all) {
    if (t.to < oldest) continue;
    const before = last.get(t.band);
    if (before && t.from - before.to <= GAP) { before.to = Math.max(before.to, t.to); continue; }
    times.push(t);
    last.set(t.band, t);
  }
}
/** What we heard ourselves grows old also while nobody looks at the day, and so nothing is asked. */
export function tidyDay() {
  const oldest = live() - DAY, before = records.size;
  for (const [key, r] of records) if (r.last < oldest) records.delete(key);
  for (const [call, { last }] of places) if (last < oldest) places.delete(call);
  times = times.filter((t) => t.to >= oldest);
  if (records.size !== before) changed();
}
function settle({ call, place, last }) { if (place && !(places.get(call)?.last > last)) places.set(call, { place, last }); }
const keyOf = (r) => `${r.call} ${r.decoder} ${Math.floor(r.first / 1000 / PART)} ${r.band}`;

// Enter what is heard now the way the server does, until it says the same.
onContact(({ decoder, freq_hz, snr_db, payload: { from: call, position: p } }, ms) => {
  const place = p && { lat: p.lat, lon: p.lon, radius: p.radius_km }, f = freq_hz / 1000;
  const r = { call, band: station.band?.name, decoder, f, first: ms, last: ms, times: 1, snr: snr_db, place, ours: true }, key = keyOf(r), known = records.get(key);
  if (!known) { records.set(key, r); if (records.size > MOST) records.delete(records.keys().next().value); } else {
    known.place ??= place;
    if (ms < known.last + 1000 && ms > known.first - 1000) return;
    Object.assign(known, { f, first: Math.min(known.first, ms), last: Math.max(known.last, ms), times: known.times + 1, snr: Math.max(known.snr ?? -99, snr_db ?? -99) });
  }
  settle({ call, place, last: ms });
  tell([known ?? r]);
});

/** Where a station said it was, whenever that was. */
export const placeOf = (call) => places.get(call)?.place ?? null;
/** Whether anybody has said where they are. */
export const hasPlaces = () => places.size > 0;

/** What is known of each station: its records, and when it was first heard, on any band and on each. */
let byCall = new Map(), indexed = -1;
function index() {
  if (indexed === version) return byCall;
  indexed = version;
  byCall = new Map();
  for (const r of records.values()) {
    let s = byCall.get(r.call);
    if (!s) byCall.set(r.call, s = { records: [], first: r.first, bands: new Map() });
    s.records.push(r);
    s.first = Math.min(s.first, r.first);
    s.bands.set(r.band, Math.min(s.bands.get(r.band) ?? Infinity, r.first));
  }
  return byCall;
}
/** The records of one station, the latest first. */
export const recordsOf = (call) => [...index().get(call)?.records ?? []].sort((a, b) => b.last - a.last);
/** How long before a moment the station listened, in milliseconds: to one band, or to any. */
function listenedBefore(ms, band) {
  let sum = 0, end = -Infinity;
  for (const t of times) {
    if (band && t.band !== band) continue;
    const from = Math.max(t.from, end), to = Math.min(t.to, ms);
    if (to > from) { sum += to - from; end = to; }
  }
  return sum;
}
const NEW = 15 * 60_000;
/** Whether a station was heard for the first time in the last quarter of an hour: `{ band, first, listened }`, where `band`
 *  is null if it is new on all of them. Nobody is new while there is less than an hour of listening to compare with. */
export function newness(call, band, now = live()) {
  const s = index().get(call), first = s && now - s.first < NEW ? s.first : s?.bands.get(band);
  if (first == null || now - first >= NEW) return null;
  const only = first === s.first ? null : band, listened = listenedBefore(first, only);
  return listened >= HOUR ? { band: only, first, listened } : null;
}
/** Who was heard on a band since then, and from which places. */
export function heardOn(band, from) {
  const calls = new Set(), at = [];
  for (const r of records.values()) {
    if (r.band !== band || r.last < from) continue;
    calls.add(r.call);
    const place = r.place ?? placeOf(r.call);
    if (place) at.push(place);
  }
  return { calls: calls.size, places: at };
}

/** Everybody heard between two moments, for each mode, the latest first. */
export function stations(from, to = Infinity) {
  const all = new Map();
  for (const r of records.values()) {
    if (r.last < from || r.first > to) continue;
    const key = `${r.decoder} ${r.call}`, s = all.get(key);
    if (!s) all.set(key, { key, ...r }); else Object.assign(s, r.last > s.last && { band: r.band, last: r.last, f: r.f, snr: r.snr, place: r.place ?? s.place }, { times: s.times + r.times });
  }
  return [...all.values()].sort((a, b) => b.last - a.last);
}
/** How many different ones there were, and which was the farthest away that really was there. */
export function summary(from, to = Infinity) {
  const calls = new Set(), there = new Map();
  for (const r of records.values()) {
    if (r.last < from || r.first > to) continue;
    calls.add(r.call);
    const place = r.place ?? placeOf(r.call);
    if (!place) continue;
    const key = `${r.call} ${place.lat} ${place.lon}`, s = there.get(key) ?? { call: r.call, place, times: 0, snr: -99, last: 0 };
    there.set(key, Object.assign(s, { times: s.times + r.times, snr: Math.max(s.snr, r.snr ?? -99) }, r.last > s.last && { last: r.last, band: r.band, decoder: r.decoder }));
  }
  let farthest = null;
  if (home.grid) for (const s of there.values()) {
    if (s.times < 2 && s.snr < CLEAR_DB) continue;
    s.km = kilometers(home, s.place);
    if (!(farthest?.km >= s.km)) farthest = s;
  }
  return { count: calls.size, placed: there.size, farthest };
}
