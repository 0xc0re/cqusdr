// The rows of Conversations: one for each signal, made of what was decoded, of what the server sees on the band, and of
// the voices, which lanes.ts follows. A row keeps its place for as long as it is there.
import { live, playhead } from './clock.js';
import { FAMILIES, VOICE, announcedAs, familyOf, modeName, nearOf, slotOf } from './families.js';
import { followed, follower } from './follow-along.js';
import { heard, heardSince, isAlways } from './heard.js';
import { allLanes, follow } from './lanes.js';
import { callsIn } from './rows.js';
import { canTell, lately, signalsAt } from './signals.js';
import { station } from './state.js';
import type { Entry } from './heard.js';
import type { Lane } from './lanes.js';
import type { Position } from './protocol-types.js';
import type { Receiver } from './receivers.js';
import type { Signal } from './signals.js';

type Signalled = {
  id: number, family: string, f: Khz,
  /** The frequency by which it has its place among the others. */
  place: Khz,
  /** Who sends, or '' while nobody knows. */
  call: string, snr: number | null, position: Position | null, first: SignalMs, last: SignalMs,
  /** What was read, the oldest first, and the same for each decoder that did. */
  said: Entry[], sources: Map<string, Entry[]>,
  /** What the server sees there, and the mode that was announced with RSID, or ''. */
  signal: Signal | null, announced: string,
  /** Goes up with each change. `heardAt` is the version of the entry that was looked at last. */
  version: number, heardAt: number,
  gone: boolean,
};
/** Something that is read, and by which decoder. */
export type TextRow = Signalled & { decoder: string, lane: null };
/** A signal in Conversations. `lane` tells a voice from the rest. */
export type Row = TextRow | Signalled & { decoder: null, lane: Lane };
/** The end of a conversation. */
export type LastHeard = { family: string | null, name: string, f: Khz, snr: number | null, ms: SignalMs };

export const GONE = 180_000;                  // milliseconds without anything, after which a row goes
const MOST = 400, MOST_SAID = 30;             // rows, and what one keeps
const JUMP = 10_000;                          // milliseconds: going so far in time begins anew
const LEAST = 4;                              // letters, before what a decoder reads by itself counts as a signal
const SWITCH = 15_000;                        // milliseconds after which another decoder's text for the same signal takes over
const CLUSTER = 4;                            // kilohertz that the stations of a time slot share
const AGAIN = 30_000;                         // milliseconds between questions for what is always decoded
/** `homes` has the row of each entry, or null for what gets none. */
let rows: Row[] = [], count = 0, homes = new WeakMap<Entry, TextRow | null>(), seen: SignalMs = -Infinity, seenAt: ClockMs = 0, last: LastHeard | null = null;
const ofLane = new Map<Lane, Row>();

export const onAir = (): Row[] => rows;
export function forgetOnAir(): void { rows = []; homes = new WeakMap(); ofLane.clear(); seen = -Infinity; last = null; }
const make = (family: string, f: Khz, now: SignalMs): Signalled => ({ id: ++count, family, f, place: f, call: '', snr: null, position: null, first: now, last: now, said: [], sources: new Map(), signal: null, announced: '', version: 0, heardAt: 0, gone: false });
const read = (family: string, decoder: string, f: Khz, now: SignalMs): TextRow => ({ ...make(family, f, now), decoder, lane: null });
/** Those of one kind that are no voices. */
const rowsOf = (family: string): TextRow[] => rows.filter((r) => !r.lane).filter((r) => r.family === family);

/** Bring them up to a moment. `most` is how many voices there may be, and `held` keeps those from coming and going.
 *  Gives how many more voices there would be. */
export function refresh(receivers: Receiver[], most: number, held: boolean): number {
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
    if (!(last && last.ms > r.last)) last = { family: r.family, name: r.lane ? r.lane.mode : modeName(r.decoder), f: r.f, snr: r.snr, ms: r.last };
    return false;
  });
  return more;
}

/** One thing that was decoded, new or with more in it than before. */
function take(e: Entry, now: SignalMs): void {
  if (e.decoder === 'rsid') return announce(e, now);
  let r = homes.get(e);
  if (r === null) return;
  if (!r || r.gone) {
    const family = familyOf(e.decoder);
    if (!family) return void homes.set(e, null);
    r = rowFor(family, e, now);
    if (!r) return;
    homes.set(e, r);
    let all = r.sources.get(e.decoder);
    if (!all) r.sources.set(e.decoder, all = []);
    const i = all.findLastIndex((q) => q.ms <= e.ms);
    all.splice(i + 1, 0, e);
    if (all.length > MOST_SAID) all.shift();
  } else if (r.heardAt >= e.version) return;
  r.heardAt = Math.max(r.heardAt, e.version);
  if (e.last >= r.last || !r.said.length) Object.assign(r, { f: e.f, last: Math.max(r.last, e.last) } satisfies Partial<typeof r>);
  if (e.snr != null) r.snr = e.snr;
  if (e.position) r.position = e.position;
  // A receiver of one's own may read the same signal as the station does, and once is enough.
  const mine = r.said.at(-1), all = r.sources.get(e.decoder);
  if (all && (!mine || mine.decoder === e.decoder || e.last - mine.last > SWITCH)) { r.said = all; r.decoder = e.decoder; }
  r.version++;
  r.call = callOf(r) ?? r.call;
}
/** Somebody said with RSID which mode comes next, and where. That is a row before anything of it was read. */
function announce(e: Entry, now: SignalMs): void {
  let r = homes.get(e);
  if (r === null || r && !r.gone && r.heardAt >= e.version) return;
  const decoder = announcedAs(e.text), family = familyOf(decoder);
  if (!decoder || !family) return void homes.set(e, null);
  if (!r || r.gone) {
    r = closest(rowsOf(family), e.f, nearOf(decoder));
    if (!r) {
      if (rows.length >= MOST) return;
      rows.push(r = read(family, decoder, e.f, Math.min(now, e.ms)));
      r.last = e.last;
    }
    homes.set(e, r);
  }
  r.heardAt = Math.max(r.heardAt, e.version);
  r.announced = modeName(decoder);
  r.snr ??= e.snr;
  // What is read tells more, unless it is from before.
  if ((r.said.at(-1)?.last ?? -Infinity) < e.last) Object.assign(r, { decoder, f: e.f } satisfies Partial<typeof r>);
  r.last = Math.max(r.last, e.last);
  r.version++;
}
function rowFor(family: string, e: Entry, now: SignalMs): TextRow | null {
  const mine = rowsOf(family), by = slotOf(family) && e.from;
  let r = by ? mine.find((q) => q.call === e.from) : closest(mine.filter((q) => !slotOf(family) || !q.call), e.f, nearOf(e.decoder));
  // What the server saw before anybody was read there.
  if (!r && by) r = mine.find((q) => (q.signal || q.announced) && !q.said.length && Math.abs(q.f - e.f) < CLUSTER);
  if (r) return r;
  if (rows.length >= MOST) return null;
  rows.push(r = read(family, e.decoder, e.f, Math.min(now, e.ms)));
  r.last = e.last;
  if (by) r.call = by;
  return r;
}
const closest = (all: TextRow[], f: Khz, near: Khz): TextRow | undefined => all.filter((r) => Math.abs(r.f - f) <= near).sort((a, b) => Math.abs(a.f - f) - Math.abs(b.f - f))[0];

/** Who sends: whoever a message is from, or in running text the call sign after the last DE. */
function callOf(r: TextRow): string | null | undefined {
  const e = r.said.at(-1);
  if (!e) return null;
  if (e.from) return e.from.slice(0, 40);
  if (!e.stream) return callsIn(e.text)[0]?.[1];
  const words = r.said.slice(-2).map((q) => q.text).join(' ').replace(/\s+/g, ' '), calls = callsIn(words).filter(([at, call]) => at + call.length < words.length); // the last one may still be growing
  return calls.findLast(([at]) => /\bDE $/i.test(words.slice(0, at)))?.[1] ?? (r.call ? null : calls.at(-1)?.[1]);
}

/** What the server sees, with or without text. */
function look(now: SignalMs): void {
  for (const s of signalsAt(now)) {
    const decoder = s.decoder ?? (s.mode === 'cw' ? 'morse' : null), family = familyOf(decoder);
    if (!decoder || !family) continue;
    let r = closest(rowsOf(family), s.f, slotOf(family) ? CLUSTER : Math.max(nearOf(decoder), (s.hi - s.lo) / 3));
    if (!r) {
      if (rows.length >= MOST || !canTell(s, lately(s, now))) continue;
      rows.push(r = read(family, decoder, s.f, now));
    }
    // Of the many in a time slot the server sees only that they are there.
    if (slotOf(family) && r.said.length) continue;
    r.signal = s;
    r.last = Math.max(r.last, now);
    if (!r.said.length) r.f = s.f;
    if (r.said.at(-1)?.snr == null) r.snr = r.snr == null ? s.snr : r.snr + (s.snr - r.snr) * .2;
  }
}

function voices(now: SignalMs): void {
  // Where no window can read a signal its receiver only hears it, and that makes no voice of it.
  const mine = followed(), ear = mine && !mine.lane && follower(), there = new Set(allLanes().filter((l) => l.s || !l.r || l.r !== ear));
  for (const l of ofLane.keys()) if (!there.has(l)) ofLane.delete(l);
  for (const l of there) {
    let r = ofLane.get(l);
    if (!r) {
      ofLane.set(l, r = { ...make(VOICE, l.f, now), decoder: null, lane: l });
      rows.push(r);
    }
    Object.assign(r, { f: l.f, last: l.last, call: l.name ?? '', snr: l.s?.snr ?? r.snr } satisfies Partial<typeof r>);
    // Its receiver went to somebody else.
    if (Math.abs(r.place - l.f) > .6) r.place = l.f;
  }
}

/** Whether there is enough of it to be shown: a letter or two is only noise. */
export const isReal = (r: Row): boolean => !!r.lane || !!r.signal || !!r.announced || !!slotOf(r.family) || r.said.reduce((n, e) => n + e.text.trim().length, 0) >= LEAST;

/** The last conversation heard here before now, or null. */
export function lastHeard(): LastHeard | null {
  const now = playhead(), e = heard().findLast((q) => q.last <= now && familyOf(q.decoder)), said = e && { family: familyOf(e.decoder), name: modeName(e.decoder), f: e.f, snr: e.snr, ms: e.last };
  return !said || last && last.ms > said.ms ? last : said;
}

// ---------- what the station decodes by itself ----------
/** Something that is always decoded, and where. */
type Always = { decoder: string, f: Khz };
let always: Always[] | null = null, alwaysFor = '', askedAt = -Infinity;
/** What is always decoded on this band, or null while that isn't known. */
export function alwaysHere(): Always[] | null { return alwaysFor === station.band?.id ? always : null; }
export async function learnAlways(): Promise<void> {
  if (!station.band) return;
  const { id } = station.band, now = performance.now();
  if (id === alwaysFor && now - askedAt < AGAIN) return;
  if (id !== alwaysFor) always = null;
  alwaysFor = id;
  askedAt = now;
  try {
    const reply = await fetch(`/api/always?band=${encodeURIComponent(id)}`);
    if (!reply.ok) return;
    const told = await reply.json();
    if (alwaysFor === id && Array.isArray(told)) always = told.filter(isAlways).map((a) => ({ decoder: a.decoder, f: a.freq_hz / 1000 }));
  } catch { /* the rows come without it */ }
}
/** The families that are always decoded here, in the order of their buttons. */
export const familiesHere = (): string[] => { const there = new Set((alwaysHere() ?? []).map((a) => familyOf(a.decoder))); return FAMILIES.filter((f) => there.has(f)); };
export const secondsSince = (ms: SignalMs): number => Math.max(0, (live() - ms) / 1000);
