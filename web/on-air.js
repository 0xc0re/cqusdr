// The rows of Conversations: one for each signal, made of what was decoded, of what the server sees on the band, and of
// the voices, which lanes.js follows. A row keeps its place for as long as it is there.
import { live, playhead } from './clock.js';
import { FAMILIES, VOICE, announcedAs, familyOf, modeName, nearOf, slotOf } from './families.js';
import { followed, follower } from './follow-along.js';
import { heard, heardSince } from './heard.js';
import { allLanes, follow } from './lanes.js';
import { callsIn } from './rows.js';
import { canTell, lately, signalsAt } from './signals.js';
import { station } from './state.js';

export const GONE = 180_000;                  // milliseconds without anything, after which a row goes
const MOST = 400, MOST_SAID = 30;             // rows, and what one keeps
const JUMP = 10_000;                          // milliseconds: going so far in time begins anew
const LEAST = 4;                              // letters, before what a decoder reads by itself counts as a signal
const SWITCH = 15_000;                        // milliseconds after which another decoder's text for the same signal takes over
const CLUSTER = 4;                            // kilohertz that the stations of a time slot share
const AGAIN = 30_000;                         // milliseconds between questions for what is always decoded
let rows = [], count = 0, homes = new WeakMap(), seen = -Infinity, seenAt = 0, last = null;
const ofLane = new Map();

export const onAir = () => rows;
export function forgetOnAir() { rows = []; homes = new WeakMap(); ofLane.clear(); seen = -Infinity; last = null; }
const make = (family, decoder, f, now) => ({ id: ++count, family, decoder, f, place: f, call: '', snr: null, position: null, first: now, last: now, said: [], sources: new Map(), signal: null, announced: '', lane: null, version: 0 });

/** Bring them up to a moment. `most` is how many voices there may be, and `held` keeps those from coming and going.
 *  Gives how many more voices there would be. */
export function refresh(receivers, most, held) {
  const now = playhead(), at = performance.now();
  if (Math.abs(now - seen - at + seenAt) > JUMP) { rows = []; homes = new WeakMap(); ofLane.clear(); }
  seen = now;
  seenAt = at;
  for (const e of heardSince(now - GONE)) if (e.ms <= now + 500) take(e, now);
  look(now);
  const more = follow(now, receivers, most, held);
  voices(now);
  rows = rows.filter((r) => {
    if (r.lane ? ofLane.get(r.lane) === r : now - r.last < GONE) return true;
    r.gone = true;
    if (!(last?.ms > r.last)) last = { family: r.family, name: r.lane ? r.lane.mode : modeName(r.decoder), f: r.f, snr: r.snr, ms: r.last };
    return false;
  });
  return more;
}

/** One thing that was decoded, new or with more in it than before. */
function take(e, now) {
  if (e.decoder === 'rsid') return announce(e, now);
  let r = homes.get(e);
  if (r === null) return;
  if (!r || r.gone) {
    const family = familyOf(e.decoder);
    if (!family) return void homes.set(e, null);
    r = rowFor(family, e, now);
    if (!r) return;
    homes.set(e, r);
    if (!r.sources.has(e.decoder)) r.sources.set(e.decoder, []);
    const all = r.sources.get(e.decoder), i = all.findLastIndex((q) => q.ms <= e.ms);
    all.splice(i + 1, 0, e);
    if (all.length > MOST_SAID) all.shift();
  } else if (r.heardAt >= e.version) return;
  r.heardAt = Math.max(r.heardAt ?? 0, e.version);
  if (e.last >= r.last || !r.said.length) Object.assign(r, { f: e.f, last: Math.max(r.last, e.last) });
  if (e.snr != null) r.snr = e.snr;
  if (e.position) r.position = e.position;
  // A receiver of one's own may read the same signal as the station does, and once is enough.
  const mine = r.said.at(-1), all = r.sources.get(e.decoder);
  if (!mine || mine.decoder === e.decoder || e.last - mine.last > SWITCH) { r.said = all; r.decoder = e.decoder; }
  r.version++;
  r.call = callOf(r) ?? r.call;
}
/** Somebody said with RSID which mode comes next, and where. That is a row before anything of it was read. */
function announce(e, now) {
  let r = homes.get(e);
  if (r === null || r && !r.gone && r.heardAt >= e.version) return;
  const decoder = announcedAs(e.text), family = familyOf(decoder);
  if (!family) return void homes.set(e, null);
  if (!r || r.gone) {
    r = closest(rows.filter((q) => q.family === family), e.f, nearOf(decoder));
    if (!r) {
      if (rows.length >= MOST) return;
      rows.push(r = make(family, decoder, e.f, Math.min(now, e.ms)));
      r.last = e.last;
    }
    homes.set(e, r);
  }
  r.heardAt = Math.max(r.heardAt ?? 0, e.version);
  r.announced = modeName(decoder);
  r.snr ??= e.snr;
  // What is read tells more, unless it is from before.
  if (!r.said.length || r.said.at(-1).last < e.last) Object.assign(r, { decoder, f: e.f });
  r.last = Math.max(r.last, e.last);
  r.version++;
}
function rowFor(family, e, now) {
  const mine = rows.filter((r) => r.family === family), by = slotOf(family) && e.from;
  let r = by ? mine.find((q) => q.call === e.from) : closest(mine.filter((q) => !slotOf(family) || !q.call), e.f, nearOf(e.decoder));
  // What the server saw before anybody was read there.
  if (!r && by) r = mine.find((q) => (q.signal || q.announced) && !q.said.length && Math.abs(q.f - e.f) < CLUSTER);
  if (r) return r;
  if (rows.length >= MOST) return null;
  rows.push(r = make(family, e.decoder, e.f, Math.min(now, e.ms)));
  r.last = e.last;
  if (by) r.call = e.from;
  return r;
}
const closest = (all, f, near) => all.filter((r) => Math.abs(r.f - f) <= near).sort((a, b) => Math.abs(a.f - f) - Math.abs(b.f - f))[0];

/** Who sends: whoever a message is from, or in running text the call sign after the last DE. */
function callOf(r) {
  const e = r.said.at(-1);
  if (e.from) return e.from.slice(0, 40);
  if (!e.stream) return callsIn(e.text)[0]?.[1];
  const words = r.said.slice(-2).map((q) => q.text).join(' ').replace(/\s+/g, ' '), calls = callsIn(words).filter(([at, call]) => at + call.length < words.length); // the last one may still be growing
  return calls.findLast(([at]) => /\bDE $/i.test(words.slice(0, at)))?.[1] ?? (r.call ? null : calls.at(-1)?.[1]);
}

/** What the server sees, with or without text. */
function look(now) {
  for (const s of signalsAt(now)) {
    const decoder = s.decoder ?? (s.mode === 'cw' ? 'morse' : null), family = familyOf(decoder);
    if (!family) continue;
    const mine = rows.filter((r) => r.family === family);
    let r = closest(mine, s.f, slotOf(family) ? CLUSTER : Math.max(nearOf(decoder), (s.hi - s.lo) / 3));
    if (!r) {
      if (rows.length >= MOST || !canTell(s, lately(s, now))) continue;
      rows.push(r = make(family, decoder, s.f, now));
    }
    // Of the many in a time slot the server sees only that they are there.
    if (slotOf(family) && r.said.length) continue;
    r.signal = s;
    r.last = Math.max(r.last, now);
    if (!r.said.length) r.f = s.f;
    if (!r.said.length || r.said.at(-1).snr == null) r.snr = r.snr == null ? s.snr : r.snr + (s.snr - r.snr) * .2;
  }
}

function voices(now) {
  // Where no window can read a signal its receiver only hears it, and that makes no voice of it.
  const mine = followed(), ear = mine && !mine.lane && follower(), there = new Set(allLanes().filter((l) => l.s || !l.r || l.r !== ear));
  for (const l of ofLane.keys()) if (!there.has(l)) ofLane.delete(l);
  for (const l of there) {
    let r = ofLane.get(l);
    if (!r) {
      ofLane.set(l, r = make(VOICE, null, l.f, now));
      r.lane = l;
      rows.push(r);
    }
    Object.assign(r, { f: l.f, last: l.last, call: l.name ?? '', snr: l.s?.snr ?? r.snr });
    // Its receiver went to somebody else.
    if (Math.abs(r.place - l.f) > .6) r.place = l.f;
  }
}

/** Whether there is enough of it to be shown: a letter or two is only noise. */
export const isReal = (r) => !!r.lane || !!r.signal || !!r.announced || !!slotOf(r.family) || r.said.reduce((n, e) => n + e.text.trim().length, 0) >= LEAST;

/** The last conversation heard here before now: { family, name, f, snr, ms }, or null. */
export function lastHeard() {
  const now = playhead(), e = heard().findLast((q) => q.last <= now && familyOf(q.decoder)), said = e && { family: familyOf(e.decoder), name: modeName(e.decoder), f: e.f, snr: e.snr, ms: e.last };
  return !said || last?.ms > said.ms ? last : said;
}

// ---------- what the station decodes by itself ----------
let always = null, alwaysFor = '', askedAt = -Infinity;
/** What is always decoded on this band: [{ decoder, f }], or null while that isn't known. */
export function alwaysHere() { return alwaysFor === station.band?.id ? always : null; }
export async function learnAlways() {
  const { id } = station.band, now = performance.now();
  if (id === alwaysFor && now - askedAt < AGAIN) return;
  if (id !== alwaysFor) always = null;
  alwaysFor = id;
  askedAt = now;
  try {
    const reply = await fetch(`/api/always?band=${encodeURIComponent(id)}`);
    if (!reply.ok) return;
    const told = await reply.json();
    if (alwaysFor === id && Array.isArray(told)) always = told.map((a) => ({ decoder: String(a.decoder), f: a.freq_hz / 1000 }));
  } catch { /* the rows come without it */ }
}
/** The families that are always decoded here, in the order of their buttons. */
export const familiesHere = () => { const there = new Set((alwaysHere() ?? []).map((a) => familyOf(a.decoder))); return FAMILIES.filter((f) => there.has(f)); };
export const secondsSince = (ms) => Math.max(0, (live() - ms) / 1000);
