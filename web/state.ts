// What the station told us, and what this browser remembers.
import { keysOf } from './util.js';
import type { Band as ServerBand, Mode, Right, Role } from './protocol-types.js';
import type { KeptReceiver } from './receivers.js';

/** A band as the page has it, in kilohertz. The server's has the same name in protocol-types.ts and is in hertz. */
export type Band = {
  id: string, name: string, lo: Khz, hi: Khz,
  /** What a first visit begins with, if the owner chose it. The mode is the server's word: see modeFor(). */
  opens: { f: Khz, mode: Mode } | null,
  /** Where each named part begins. */
  segments: [Khz, string][],
  on: boolean, own: boolean,
};
export type Station = {
  name: string, role: Role, listeners: number, maxReceivers: number, bands: Band[], band: Band | null,
  features: Set<string>, decoders: Set<string>, missing: Map<string, string>, usual: Map<string, Khz[]>,
  /** How far back the station went at `historyAt`. */
  historySeconds: number, historyAt: ClockMs,
};
/** What a list of the store has: an entry of the logbook, or a bookmark. */
export type Item = { id: string };
/** One as the browser kept it. An older page wrote less, such as entries without a day, and it may be damaged: only the
 *  id is certain, and the rest has to be looked at. */
export type Kept<T extends Item> = Item & { [K in Exclude<keyof T, 'id'>]?: unknown };
/** Day and time in UTC, megahertz and mode in words, and a note. `c` is the call sign, in entries of old. */
export type LogEntry = Item & { d: string, t: string, f: string, m: string, n: string, c?: string };
/** A bookmark of one's own. `mode` is a name of modes.ts if it is still one. */
export type Mark = Item & { n: string, f: Khz, mode: string, folder?: string, note?: string };
/** The receivers of a band as the browser kept them. Each field has to be looked at, as with `Kept`. */
export type KeptLayout = { [K in keyof KeptReceiver]?: unknown }[];
/** What this browser remembers. */
export type Store = {
  /** The receivers of each band by its id, and what is docked where: read with care where they are used. */
  layouts: Record<string, KeptLayout>, docks: { sizes?: Record<string, unknown>, windows?: Record<string, unknown> },
  log: Kept<LogEntry>[], marks: Kept<Mark>[], name: string, call: string,
  theme: string, ramp: string, look: string, bright: number, contrast: number, tint: boolean, relief: boolean, tilt: number, even: boolean, ground: boolean, calm: boolean,
  words: boolean, captions: boolean, captionRoom: number, captionLines: boolean, others: boolean,
  /** Pixels of the signal line, or -1 for what suits the screen. */
  spectrum: number,
  thrifty: boolean, world: boolean, talk: boolean, visitorView: boolean, met: boolean,
  notify: Record<string, boolean>, layers: Record<string, boolean>,
  only: string, sift: string, order: string, markOrder: string,
  /** In percent, and in minutes. */
  volume: number, rollOff: number,
  /** When something was used, watched or read last, by the clock of this computer in milliseconds since 1970. */
  watch: Record<string, number>, used: Record<string, number>, chatRead: number,
};

export const station: Station = {
  name: '', role: 'visitor', listeners: 1, maxReceivers: 1,
  bands: [], band: null,
  /** Things the server says it can do, such as "world" or "search". */
  features: new Set(),
  /** Text decoders that work here, by id, and why the others don't. */
  decoders: new Set(), missing: new Map(),
  /** Where each is commonly used, in kilohertz. */
  usual: new Map(),
  historySeconds: 0, historyAt: 0,
};

/** The band that is on, for what can only happen while there is one. Before the station has said which, `station.band` is null. */
export function theBand(): Band { if (!station.band) throw new Error('There is no band yet'); return station.band; }

/** Frequencies in the interface are in kilohertz; the server speaks hertz. */
export function readBand(b: ServerBand): Band {
  return {
    id: b.id, name: b.name, lo: b.low_hz / 1000, hi: b.high_hz / 1000,
    opens: b.opens_with && { f: b.opens_with[0] / 1000, mode: b.opens_with[1] },
    segments: b.segments.map(([hz, name]): [Khz, string] => [hz / 1000, name]),
    /** Whoever picks it gets it at once and moves nobody. */
    on: !!b.on,
    /** Only for the owner, and nobody else takes the radio from it. */
    own: !!b.owner_only,
  };
}

const LISTS = ['log', 'marks'] as const;
const KEY = new URLSearchParams(location.search).has('demo') ? 'cqusdr-demo' : 'cqusdr';
export const store: Store = { layouts: {}, docks: {}, log: [], marks: [], name: '', theme: 'e13', ramp: 'cqusdr', look: 'waterfall', bright: 0, contrast: 0, words: true, captions: true, calm: true, others: true, captionRoom: -1, captionLines: false, tint: false, relief: false, tilt: 45, even: false, thrifty: false, notify: {}, call: '', spectrum: -1, world: false, talk: false, only: '', layers: {}, visitorView: false, volume: 60, rollOff: 15, sift: '', ground: true, order: '', watch: {}, markOrder: 'f', used: {}, chatRead: 0, met: false };
const fieldsOf = (all: Store): Record<string, unknown> => all, listsOf = (all: Store): Record<typeof LISTS[number], Item[]> => all;
try {
  const kept = read(), fields = fieldsOf(store);
  for (const k in fields) if (kept[k] != null && typeof kept[k] === typeof fields[k]) fields[k] = kept[k];
} catch { /* a blocked store starts empty */ }
for (const [id, all] of Object.entries(store.layouts)) { const kept = layoutOf(all); if (kept) store.layouts[id] = kept; else delete store.layouts[id]; }
for (const k of LISTS) { const all = fieldsOf(store)[k]; listsOf(store)[k] = Array.isArray(all) ? named(all) : []; }

export const isOwner = (): boolean => station.role === 'owner' && !store.visitorView;
/** Whether to offer other people's receivers: to the owner, and to visitors if the owner lets them. To an
 *  owner who looks as a visitor it would show what is only theirs. */
export const hasElsewhere = (): boolean => station.features.has('elsewhere') && (station.role !== 'owner' || isOwner());
/** Someone the owner lets help. They read what visitors read; the server decides all the rest. */
export const isHelper = (): boolean => station.features.has('helper');
/** Whether they belong to the station, so that it needs no introduction. */
export const isTeam = (): boolean => isOwner() || isHelper();
/** What an owner may give a helper, by the names the server has for it, in words after "may". */
export const RIGHTS: Record<Right, string> = { band: 'change the band without a vote', chat: 'remove chat messages', bookmarks: 'edit the bookmarks for everyone', listeners: 'see who listens, and end or block connections' };
/** Whether they may do one of these, so that it is offered. The server decides anew each time. */
export const mayDo = (right: Right): boolean => isOwner() || isHelper() && station.features.has(`may:${right}`);
/** All that a helper has of them, for a sentence, or nothing. */
export const listRights = (has: (right: Right) => boolean): string => keysOf(RIGHTS).filter(has).map((r) => RIGHTS[r]).join('; ');

// ---------- keeping it ----------
// All tabs share one store. Each saves only what was changed in it, so that what the others saved stays.
// Two may save in the same moment, and the later one then writes over what it hadn't read yet. So with the
// store goes when each tab saved last: by that a tab sees that its own is missing, and saves it again.
let saver = 0, collect = () => {};
const TAB = `t${Math.random().toString(36).slice(2)}`;
const LATELY = 60_000; // milliseconds after which every tab has seen what was saved
const MOST_BASES = 5;
/** The store as it was read or saved here, with when, oldest first. What differs from the last was changed in this tab. */
type Base = { at: number, all: Store };
let bases: Base[] = [{ at: 0, all: copy(store) }];
const lastBase = () => bases.at(-1)!; // there is always one
const MOST_LAYOUTS = 100; // bands; those that were opened first go first
/** `fn` fills in the current layout just before saving. */
export function beforeSave(fn: () => void): void { collect = fn; }
const listeners: (() => void)[] = [];
/** `fn` is called when another tab changed the logbook or the bookmarks. */
export function onOtherTab(fn: () => void): void { listeners.push(fn); }
export function save(): void {
  clearTimeout(saver);
  saver = setTimeout(() => {
    collect();
    for (const id of Object.keys(store.layouts).slice(0, -MOST_LAYOUTS)) if (id !== station.band?.id) delete store.layouts[id];
    try {
      const kept = read(), base = baseOf(kept), { saved, ...rest } = kept, was = fieldsOf(base), mine = fieldsOf(store);
      takeOver(kept, base);
      const all = Object.fromEntries(Object.keys(mine).map((k) => [k, k in kept ? merge(was[k], mine[k], kept[k]) : mine[k]]));
      const last = lastBase().at;
      if (same(all, rest)) { bases = [{ at: last, all: copy(store) }]; return; }
      const now = Math.max(Date.now(), last + 1), others = Object.entries(isMap(saved) ? saved : {}).filter(([, at]) => Math.abs(now - Number(at)) < LATELY);
      localStorage.setItem(KEY, JSON.stringify({ ...all, saved: { ...Object.fromEntries(others), [TAB]: now } }));
      bases = [...bases, { at: now, all: copy(store) }].filter((b, i, list) => i > list.length - 3 || now - list[i + 1]!.at < LATELY).slice(-MOST_BASES);
    } catch { /* private windows may refuse */ }
  }, 300);
}
addEventListener('storage', (e) => {
  if (e.key !== KEY || !e.newValue) return;
  try {
    const kept = read(), base = baseOf(kept);
    takeOver(kept, base);
    if (base !== lastBase().all) save();
  } catch { /* then this tab goes on with what it has */ }
});
/** What whoever wrote `kept` knew of this tab: less than was saved here, if they hadn't seen the last of it. */
function baseOf(kept: Record<string, unknown>): Store {
  const last = lastBase(), { saved } = kept;
  // Without any times it was emptied, not saved by another tab, and nothing is to be brought back.
  if (!isMap(saved) || Date.now() - last.at > LATELY) return last.all;
  const seen = Number(saved[TAB]) || 0;
  return (bases.findLast(({ at }) => at <= seen) ?? bases[0] ?? last).all;
}

/** What the browser keeps now. A damaged store is an empty one. */
function read(): Record<string, unknown> {
  const words = localStorage.getItem(KEY);
  try { const kept = JSON.parse(words ?? '{}'); return isMap(kept) ? kept : {}; } catch { return {}; }
}
function isMap(v: unknown): v is Record<string, unknown> { return !!v && typeof v === 'object' && !Array.isArray(v); }
/** The receivers of a band, or null if it is something else. */
function layoutOf(v: unknown): KeptLayout | null { return Array.isArray(v) ? v.filter(isMap) : null; }
function same(a: unknown, b: unknown): boolean { return JSON.stringify(a) === JSON.stringify(b); }
function copy<T>(v: T): T { return JSON.parse(JSON.stringify(v)) as T; } // everything in the store is plain data

/** Bring in the lists of the other tabs, and their layouts for the bands that aren't shown here. */
function takeOver(kept: Record<string, unknown>, base: Store): void {
  const ours = listsOf(store), before = listsOf(base);
  let news = false;
  for (const k of LISTS) {
    const list = kept[k];
    if (!Array.isArray(list)) continue;
    const theirs = named(list), all = mergeList(before[k], ours[k], theirs), held = new Map(ours[k].map((item) => [item.id, item]));
    news ||= !same(all, ours[k]);
    // Rows on the screen hold on to their entries, so these stay the same objects.
    ours[k] = all.map((item) => Object.assign(held.get(item.id) ?? item, item));
    before[k] = copy(theirs);
  }
  if (isMap(kept.layouts)) {
    for (const id of new Set([...Object.keys(base.layouts), ...Object.keys(kept.layouts)])) {
      if (id === station.band?.id || !same(base.layouts[id], store.layouts[id])) continue;
      const theirs = layoutOf(kept.layouts[id]);
      if (!theirs) { delete store.layouts[id]; delete base.layouts[id]; continue; }
      store.layouts[id] = theirs;
      base.layouts[id] = copy(theirs);
    }
  }
  if (news) for (const fn of listeners) fn();
}

function hasId(item: Record<string, unknown>): item is Item { return typeof item.id === 'string' && !!item.id; }
/** Give every item of a list an `id` to know it by. One that has none gets the same in every tab. */
function named(list: unknown[]): Item[] {
  const seen = new Map<string, number>();
  return list.filter(isMap).map((item) => {
    if (hasId(item)) return item;
    const words = JSON.stringify(item), count = (seen.get(words) ?? 0) + 1;
    seen.set(words, count);
    return { ...item, id: `${words} ${count}` };
  });
}
/** A new item for a list. */
export const item = <T extends object>(fields: T): T & Item => ({ ...fields, id: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}` });

/** `kept` with what was changed here since `was`. */
function merge(was: unknown, mine: unknown, kept: unknown): unknown {
  if (Array.isArray(mine)) return Array.isArray(kept) ? mergeList(was as Item[], mine as Item[], named(kept)) : mine; // the only lists in the store are those of LISTS
  if (!isMap(mine)) return typeof kept === typeof mine && same(was, mine) ? kept : mine;
  if (!isMap(kept)) return mine;
  const out: Record<string, unknown> = { ...kept }, old = isMap(was) ? was : {};
  for (const k of new Set([...Object.keys(old), ...Object.keys(mine)])) {
    if (same(old[k], mine[k])) continue;
    if (k in mine) out[k] = mine[k]; else delete out[k];
  }
  return out;
}
function mergeList(was: Item[], mine: Item[], kept: Item[]): Item[] {
  const by = (list: Item[]) => new Map(list.map((i) => [i.id, i])), old = by(was), here = by(mine), there = by(kept);
  const changed = (i: Item) => !same(i, old.get(i.id));
  const out = kept.filter(({ id }) => here.has(id) || !old.has(id)).map((i) => { const own = here.get(i.id); return own && changed(own) ? own : i; });
  // What is new here goes after what it follows here. Words just written outlive a removal elsewhere.
  mine.forEach((i, n) => {
    if (!there.has(i.id) && changed(i)) out.splice(out.findIndex(({ id }) => id === mine[n - 1]?.id) + 1, 0, i);
  });
  return out;
}
