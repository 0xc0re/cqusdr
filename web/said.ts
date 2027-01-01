// What our receivers read, by where on the band it was: the words of voices, as overs with their
// times. It is kept while the station can still play it, whatever is on the screen. Knows nothing of the page.
import { live, span, timeOf } from './clock.js';
import { listenerOf, onRefused } from './link.js';
import { grouper } from './overs.js';
import { onWords } from './words.js';
import type { Listener } from './link.js';
import type { Grouper, News, Over, Run, Said } from './overs.js';

/** A word as it is shown. It may still change while it is a `draft`. */
export type SaidWord = Said & { draft?: true };
/** What was said near a frequency without a long pause, to be shown. `key` stays the same while it grows. */
export type SaidOver = { key: number, start: SignalMs, end: SignalMs, words: SaidWord[], run: Run, f: Khz };
/** An over with what of it is news, and when that came last. */
type Entry = { id: number, place: SaidAt, over: Over, run: Run, f: Khz, said: SaidWord[], at: ClockMs };
type SaidAt = { f: Khz, entries: Entry[], overs: SaidOver[] };

const SAME = .3;            // kilohertz within which it is the same place
const PLACES = 40, OVERS = 300;
const JOIN = 2000;          // milliseconds: what goes on so soon after what is known already belongs to it
const EDGE = 250;           // and by which the time of a word may differ when it is read again
const GONE = 12_000;        // a draft that nothing followed
let places: SaidAt[] = [];  // the one used last at the end
let count = 0, made = 0;
const groups = new Map<Listener, { group: Grouper, at: ClockMs }>(); // receiver -> its grouper, and when that was used
const homes = new Map<Over, Entry>(); // over of the grouper -> its entry
const refusals = new WeakMap<Listener, { why: string, f: Khz, rid: number | null | undefined }>();

/** The overs near a frequency, oldest first. */
export function saidNear(f: Khz, far: Khz): SaidOver[] {
  const near = places.filter((p) => Math.abs(p.f - f) < far && p.overs.length);
  return near.length < 2 ? near[0]?.overs ?? [] : near.flatMap((p) => p.overs).sort((a, b) => a.start - b.start);
}
/** Grows whenever something of it changed. */
export const saidSoFar = (): number => count;
/** Why a receiver gets no captions, or ''. Null when it has gone elsewhere since that was said. */
export function whyNoWords(r: Listener): string | null {
  const no = refusals.get(r);
  return !no || no.rid !== r.rid ? '' : Math.abs(no.f - r.f) > .05 ? null : no.why;
}
/** Another band: none of it can be played there. */
export function forgetSaid(): void { places = []; groups.clear(); homes.clear(); count++; }

onRefused((why, r) => { if (r?.el) { refusals.set(r, { why: String(why).slice(0, 300), f: r.f, rid: r.rid }); count++; } });
onWords((id, item) => {
  const r = listenerOf(id), p = item.payload, f = item.freq_hz / 1000;
  if (!r?.el || !Number.isFinite(f)) return;
  if (p.type !== 'words') return;
  if (p.words?.length) refusals.delete(r);
  let g = groups.get(r);
  if (!g) groups.set(r, g = { group: grouper(timeOf, live), at: 0 });
  const place = placeAt(f);
  g.at = performance.now();
  settle(g.group.take(item, f, r.digital ? r.talker ?? null : null), place);
});

function placeAt(f: Khz): SaidAt {
  let p = places.filter((q) => Math.abs(q.f - f) < SAME).sort((a, b) => Math.abs(a.f - f) - Math.abs(b.f - f))[0];
  if (p) places.splice(places.indexOf(p), 1); else p = { f, entries: [], overs: [] };
  places.push(p);
  if (places.length > PLACES) release(places.shift()!.entries); // it has many
  return p;
}
function release(entries: Entry[]): void { for (const e of entries) homes.delete(e.over); }

/** `place` is where the new ones among them belong. */
function settle({ made: more, changed, gone }: News, place?: SaidAt): void {
  if (place) for (const over of more) {
    const e: Entry = { id: ++made, place, over, run: over.run, f: over.f, said: [], at: performance.now() };
    homes.set(over, e);
    place.entries.push(e);
    if (place.entries.length > OVERS) release(place.entries.splice(0, 1));
  }
  const touched = new Set<SaidAt>();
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
    e.said = fresh(e, [...over.words, ...(over.draft ?? []).map((w): SaidWord => ({ ...w, draft: true }))]);
    touched.add(e.place);
  }
  for (const p of touched) join(p);
}
/** Whoever goes back hears the same again, and it is read again. What is there already stays as it was. */
function fresh(e: Entry, words: SaidWord[]): SaidWord[] {
  const { entries } = e.place, old = entries.slice(0, entries.indexOf(e)).filter((o) => o.run !== e.run && o.said.length).map((o): [SignalMs, SignalMs] => [o.said[0]!.ms - EDGE, o.said.at(-1)!.ms + EDGE]); // those without words are left out
  return words.filter((w) => !old.some(([a, b]) => w.ms >= a && w.ms <= b));
}
const lasts = (w: Said): number => 150 + 60 * w.text.length; // milliseconds, about
// Only entries with words are put together, so each over has some.
function join(place: SaidAt): void {
  const out: SaidOver[] = [];
  for (const e of place.entries.filter((q) => q.said.length).sort((a, b) => a.said[0]!.ms - b.said[0]!.ms)) {
    const before = out.at(-1), from = e.said[0]!.ms;
    if (before && before.run !== e.run && from - before.end < JOIN) before.words = [...before.words, ...e.said].sort((a, b) => a.ms - b.ms);
    else out.push({ key: e.id, start: from, end: from, words: e.said, run: e.run, f: e.f });
    const last = out.at(-1)!, w = last.words.at(-1)!;
    last.end = w.ms + lasts(w);
  }
  place.overs = out;
  count++;
}

/** What the station doesn't keep any more goes, and drafts that nothing followed. Called now and then. */
export function tidySaid(): void {
  const oldest = live() - span() * 1000, now = performance.now();
  for (const [r, g] of groups) {
    if (now - g.at > GONE) { settle(g.group.drop()); if (r.gone || r.rid == null) groups.delete(r); }
  }
  for (const p of places) {
    // Of one that says only what is there already nothing is shown, but it may still go on.
    const old = p.entries.filter((e) => e.said.length ? e.said.at(-1)!.ms < oldest : now - e.at > 60_000);
    if (!old.length) continue;
    for (const e of old) for (const g of groups.values()) g.group.forget(e.over);
    release(old);
    p.entries = p.entries.filter((e) => !old.includes(e));
    join(p);
  }
  places = places.filter((p) => p.entries.length);
}
