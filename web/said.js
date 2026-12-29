// What our receivers read, by where on the band it was: the words of voices and of Morse, as overs with their
// times. It is kept while the station can still play it, whatever is on the screen. Knows nothing of the page.
import { live, span, timeOf } from './clock.js';
import { listenerOf, onRefused } from './link.js';
import { grouper } from './overs.js';
import { onWords } from './words.js';

const SAME = .3;            // kilohertz within which it is the same place, for a voice
const SAME_MORSE = .08;
const PLACES = 40, OVERS = 300;
const JOIN = 2000;          // milliseconds: what goes on so soon after what is known already belongs to it
const EDGE = 250;           // and by which the time of a word may differ when it is read again
const MORSE_PAUSE = 4000, MORSE_LONG = 420, MORSE_WORD = 60; // milliseconds without a letter, and letters of an over and of a word
const GONE = 12_000;        // a draft that nothing followed
let places = [];            // { kind, f, entries, overs, version, used }, the one used last at the end
let count = 0, made = 0;
const groups = new Map();   // receiver -> its grouper
const keyed = new Map();    // receiver -> { entry, last, open } of the Morse it reads
const homes = new Map();    // over of the grouper -> its entry
const refusals = new WeakMap();

/** The overs near a frequency, oldest first: { key, start, end, words, f }. A word is { ms, text, sure }. */
export function saidNear(kind, f, far) {
  const near = places.filter((p) => p.kind === kind && Math.abs(p.f - f) < far && p.overs.length);
  return near.length < 2 ? near[0]?.overs ?? [] : near.flatMap((p) => p.overs).sort((a, b) => a.start - b.start);
}
/** Grows whenever something of it changed. */
export const saidSoFar = () => count;
/** Why a receiver gets no captions, or ''. Null when it has gone elsewhere since that was said. */
export function whyNoWords(r) {
  const no = refusals.get(r);
  return !no || no.rid !== r.rid ? '' : Math.abs(no.f - r.f) > .05 ? null : no.why;
}
/** Another band: none of it can be played there. */
export function forgetSaid() { places = []; groups.clear(); keyed.clear(); homes.clear(); count++; }

onRefused((why, r) => { if (r?.el) { refusals.set(r, { why: String(why).slice(0, 300), f: r.f, rid: r.rid }); count++; } });
onWords((id, item) => {
  const r = listenerOf(id), p = item.payload, f = item.freq_hz / 1000;
  if (!r?.el || !Number.isFinite(f)) return;
  if (p.type === 'words') {
    if (p.words?.length) refusals.delete(r);
    if (!groups.has(r)) groups.set(r, { group: grouper(timeOf, live), at: 0 });
    const g = groups.get(r), place = placeAt('voice', f);
    g.at = performance.now();
    settle(place, g.group.take(item, f, r.digital ? r.talker ?? null : null));
  } else if (p.type === 'stream' && (item.decoder === 'morse' || item.decoder === 'cwskim')) key(r, f, timeOf(item.at) ?? live(), String(p.text));
});

function placeAt(kind, f) {
  const near = kind === 'morse' ? SAME_MORSE : SAME;
  let p = places.filter((q) => q.kind === kind && Math.abs(q.f - f) < near).sort((a, b) => Math.abs(a.f - f) - Math.abs(b.f - f))[0];
  if (p) places.splice(places.indexOf(p), 1); else p = { kind, f, entries: [], overs: [] };
  places.push(p);
  if (places.length > PLACES) release(places.shift().entries);
  return p;
}
function release(entries) { for (const e of entries) homes.delete(e.over); }

function settle(place, { made: more, changed, gone }) {
  for (const over of more) {
    const e = { id: ++made, place, over, run: over.run, f: over.f, said: [], at: performance.now() };
    homes.set(over, e);
    place.entries.push(e);
    if (place.entries.length > OVERS) release(place.entries.splice(0, 1));
  }
  const touched = new Set();
  for (const over of gone) {
    const e = homes.get(over);
    if (!e) continue;
    homes.delete(over);
    e.place.entries = e.place.entries.filter((x) => x !== e);
    touched.add(e.place);
  }
  for (const over of changed) {
    const e = homes.get(over);
    if (!e) continue;
    e.at = performance.now();
    e.said = fresh(e, [...over.words, ...(over.draft ?? []).map((w) => ({ ...w, draft: true }))]);
    touched.add(e.place);
  }
  for (const p of touched) join(p);
}
/** Whoever goes back hears the same again, and it is read again. What is there already stays as it was. */
function fresh(e, words) {
  const { entries } = e.place, old = entries.slice(0, entries.indexOf(e)).filter((o) => o.run !== e.run && o.said.length).map((o) => [o.said[0].ms - EDGE, o.said.at(-1).ms + EDGE]);
  return words.filter((w) => !old.some(([a, b]) => w.ms >= a && w.ms <= b));
}
const lasts = (w) => 150 + 60 * w.text.length; // milliseconds, about
function join(place) {
  const out = [];
  for (const e of place.entries.filter((q) => q.said.length).sort((a, b) => a.said[0].ms - b.said[0].ms)) {
    const before = out.at(-1), from = e.said[0].ms;
    if (before && before.run !== e.run && from - before.end < JOIN) before.words = [...before.words, ...e.said].sort((a, b) => a.ms - b.ms);
    else out.push({ key: e.id, start: from, words: e.said, run: e.run, f: e.f });
    const last = out.at(-1), w = last.words.at(-1);
    last.end = Math.max(w.ms + lasts(w), w.till ?? 0);
  }
  place.overs = out;
  count++;
}

// ---------- Morse, which comes letter by letter ----------
function key(r, f, ms, letters) {
  const place = placeAt('morse', f);
  let k = keyed.get(r);
  const long = k?.entry.said.reduce((n, w) => n + w.text.length + 1, 0) > MORSE_LONG && !k.open;
  if (!k || k.entry.place !== place || ms < k.last - 3000 || ms - k.last > MORSE_PAUSE || long) {
    const run = long && k.entry.place === place ? k.run : {}, entry = { id: ++made, place, over: {}, run, f, said: [], all: [] };
    keyed.set(r, k = { entry, run, last: ms, open: false });
    place.entries.push(entry);
    if (place.entries.length > OVERS) place.entries.shift();
  }
  k.last = ms;
  const { all } = k.entry;
  for (const c of letters.slice(0, 200)) {
    if (/\s/.test(c)) { k.open = false; continue; }
    if (!k.open || all.at(-1).text.length >= MORSE_WORD) { all.push({ ms, text: '', sure: 1 }); k.open = true; }
    Object.assign(all.at(-1), { text: all.at(-1).text + c, till: ms });
  }
  k.entry.at = performance.now();
  k.entry.said = fresh(k.entry, all);
  join(place);
}

/** What the station doesn't keep any more goes, and drafts that nothing followed. Called now and then. */
export function tidySaid() {
  const oldest = live() - span() * 1000, now = performance.now();
  for (const [r, g] of groups) {
    if (now - g.at > GONE) { settle(null, g.group.drop()); if (r.gone || r.rid == null) groups.delete(r); }
  }
  for (const r of keyed.keys()) if (r.gone || r.rid == null) keyed.delete(r);
  for (const p of places) {
    // Of one that says only what is there already nothing is shown, but it may still go on.
    const old = p.entries.filter((e) => e.said.length ? e.said.at(-1).ms < oldest : now - e.at > 60_000);
    if (!old.length) continue;
    for (const e of old) for (const g of groups.values()) g.group.forget(e.over);
    release(old);
    p.entries = p.entries.filter((e) => !old.includes(e));
    join(p);
  }
  places = places.filter((p) => p.entries.length);
}
