// What the station told us, and what this browser remembers.
export const station = {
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

/** Frequencies in the interface are in kilohertz; the server speaks hertz. */
export function readBand(b) {
  return {
    id: b.id, name: b.name, lo: b.low_hz / 1000, hi: b.high_hz / 1000,
    opens: b.opens_with && { f: b.opens_with[0] / 1000, mode: b.opens_with[1].toUpperCase() },
    segments: b.segments.map(([hz, name]) => [hz / 1000, name]),
    /** Whoever picks it gets it at once and moves nobody. */
    on: !!b.on,
    /** Only for the owner. A helper asks before leaving it. */
    own: !!b.owner_only,
  };
}

const KEY = new URLSearchParams(location.search).has('demo') ? 'cqusdr-demo' : 'cqusdr';
export const store = { layouts: {}, docks: {}, log: [], marks: [], name: '', theme: 'e13', ramp: 'cqusdr', look: 'waterfall', bright: 0, contrast: 0, words: true, captions: true, calm: true, others: true, captionRoom: -1, captionLines: false, tint: false, relief: false, tilt: 45, even: false, thrifty: false, notify: {}, call: '', spectrum: -1, world: false, talk: false, only: '', layers: {}, visitorView: false, volume: 60, rollOff: 15, sift: '', ground: true, order: '', watch: {}, markOrder: 'f', used: {}, chatRead: 0, met: false };
try {
  const kept = read();
  for (const k in store) if (typeof kept[k] === typeof store[k]) store[k] = kept[k];
} catch { /* a blocked store starts empty */ }
for (const k of ['log', 'marks']) store[k] = Array.isArray(store[k]) ? named(store[k]) : [];

export const isOwner = () => station.role === 'owner' && !store.visitorView;
/** Whether to offer other people's receivers: to the owner, and to visitors if the owner lets them. To an
 *  owner who looks as a visitor it would show what is only theirs. */
export const hasElsewhere = () => station.features.has('elsewhere') && (station.role !== 'owner' || isOwner());
/** Someone the owner lets help. They read what visitors read; the server decides all the rest. */
export const isHelper = () => station.features.has('helper');
/** Whether they belong to the station, so that it needs no introduction. */
export const isTeam = () => isOwner() || isHelper();
/** What an owner may give a helper, by the names the server has for it, in words after "may". */
export const RIGHTS = { band: 'change the band without a vote', chat: 'remove chat messages', bookmarks: 'edit the bookmarks for everyone', listeners: 'see who listens, and end or block connections' };
/** Whether they may do one of these, so that it is offered. The server decides anew each time. */
export const mayDo = (right) => isOwner() || isHelper() && station.features.has(`may:${right}`);
/** All that a helper has of them, for a sentence, or nothing. */
export const listRights = (has) => Object.keys(RIGHTS).filter(has).map((r) => RIGHTS[r]).join('; ');

// ---------- keeping it ----------
// All tabs share one store. Each saves only what was changed in it, so that what the others saved stays.
// Two may save in the same moment, and the later one then writes over what it hadn't read yet. So with the
// store goes when each tab saved last: by that a tab sees that its own is missing, and saves it again.
let saver, collect = () => {};
const TAB = `t${Math.random().toString(36).slice(2)}`;
const LATELY = 60_000; // milliseconds after which every tab has seen what was saved
const MOST_BASES = 5;
/** The store as it was read or saved here, with when, oldest first. What differs from the last was changed in this tab. */
let bases = [{ at: 0, all: copy(store) }];
const MOST_LAYOUTS = 100; // bands; those that were opened first go first
/** `fn` fills in the current layout just before saving. */
export function beforeSave(fn) { collect = fn; }
const listeners = [];
/** `fn` is called when another tab changed the logbook or the bookmarks. */
export function onOtherTab(fn) { listeners.push(fn); }
export function save() {
  clearTimeout(saver);
  saver = setTimeout(() => {
    collect();
    for (const id of Object.keys(store.layouts).slice(0, -MOST_LAYOUTS)) if (id !== station.band?.id) delete store.layouts[id];
    try {
      const kept = read(), base = baseOf(kept), { saved, ...rest } = kept;
      takeOver(kept, base);
      const all = Object.fromEntries(Object.keys(store).map((k) => [k, k in kept ? merge(base[k], store[k], kept[k]) : store[k]]));
      const last = bases.at(-1).at;
      if (same(all, rest)) { bases = [{ at: last, all: copy(store) }]; return; }
      const now = Math.max(Date.now(), last + 1), others = Object.entries(isMap(saved) ? saved : {}).filter(([, at]) => Math.abs(now - at) < LATELY);
      localStorage.setItem(KEY, JSON.stringify({ ...all, saved: { ...Object.fromEntries(others), [TAB]: now } }));
      bases = [...bases, { at: now, all: copy(store) }].filter((b, i, list) => i > list.length - 3 || now - list[i + 1].at < LATELY).slice(-MOST_BASES);
    } catch { /* private windows may refuse */ }
  }, 300);
}
addEventListener('storage', (e) => {
  if (e.key !== KEY || !e.newValue) return;
  try {
    const kept = read(), base = baseOf(kept);
    takeOver(kept, base);
    if (base !== bases.at(-1).all) save();
  } catch { /* then this tab goes on with what it has */ }
});
/** What whoever wrote `kept` knew of this tab: less than was saved here, if they hadn't seen the last of it. */
function baseOf(kept) {
  const last = bases.at(-1), seen = Number(kept.saved?.[TAB]) || 0;
  // Without any times it was emptied, not saved by another tab, and nothing is to be brought back.
  if (!isMap(kept.saved) || Date.now() - last.at > LATELY) return last.all;
  return (bases.findLast(({ at }) => at <= seen) ?? bases[0]).all;
}

/** What the browser keeps now. A damaged store is an empty one. */
function read() {
  const words = localStorage.getItem(KEY);
  try { const kept = JSON.parse(words ?? '{}'); return isMap(kept) ? kept : {}; } catch { return {}; }
}
function isMap(v) { return !!v && typeof v === 'object' && !Array.isArray(v); }
function same(a, b) { return JSON.stringify(a) === JSON.stringify(b); }
function copy(v) { return JSON.parse(JSON.stringify(v)); }

/** Bring in the lists of the other tabs, and their layouts for the bands that aren't shown here. */
function takeOver(kept, base) {
  let news = false;
  for (const k of ['log', 'marks']) {
    if (!Array.isArray(kept[k])) continue;
    const theirs = named(kept[k]), all = mergeList(base[k], store[k], theirs), held = new Map(store[k].map((item) => [item.id, item]));
    news ||= !same(all, store[k]);
    // Rows on the screen hold on to their entries, so these stay the same objects.
    store[k] = all.map((item) => held.has(item.id) ? Object.assign(held.get(item.id), item) : item);
    base[k] = copy(theirs);
  }
  if (isMap(kept.layouts)) {
    for (const id of new Set([...Object.keys(base.layouts), ...Object.keys(kept.layouts)])) {
      if (id === station.band?.id || !same(base.layouts[id], store.layouts[id])) continue;
      if (!kept.layouts[id]) { delete store.layouts[id]; delete base.layouts[id]; continue; }
      store.layouts[id] = kept.layouts[id];
      base.layouts[id] = copy(kept.layouts[id]);
    }
  }
  if (news) for (const fn of listeners) fn();
}

/** Give every item of a list an `id` to know it by. One that has none gets the same in every tab. */
function named(list) {
  const seen = new Map();
  return list.filter(isMap).map((item) => {
    if (item.id) return item;
    const words = JSON.stringify(item), count = (seen.get(words) ?? 0) + 1;
    seen.set(words, count);
    return { ...item, id: `${words} ${count}` };
  });
}
/** A new item for a list. */
export const item = (fields) => ({ ...fields, id: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}` });

/** `kept` with what was changed here since `was`. */
function merge(was, mine, kept) {
  if (Array.isArray(mine)) return Array.isArray(kept) ? mergeList(was, mine, named(kept)) : mine;
  if (!isMap(mine)) return typeof kept === typeof mine && same(was, mine) ? kept : mine;
  if (!isMap(kept)) return mine;
  const out = { ...kept };
  for (const k of new Set([...Object.keys(was), ...Object.keys(mine)])) {
    if (same(was[k], mine[k])) continue;
    if (k in mine) out[k] = mine[k]; else delete out[k];
  }
  return out;
}
function mergeList(was, mine, kept) {
  const by = (list) => new Map(list.map((i) => [i.id, i])), old = by(was), here = by(mine), there = by(kept);
  const changed = (i) => !same(i, old.get(i.id));
  const out = kept.filter(({ id }) => here.has(id) || !old.has(id)).map((i) => here.has(i.id) && changed(here.get(i.id)) ? here.get(i.id) : i);
  // What is new here goes after what it follows here. Words just written outlive a removal elsewhere.
  mine.forEach((i, n) => {
    if (!there.has(i.id) && changed(i)) out.splice(out.findIndex(({ id }) => id === mine[n - 1]?.id) + 1, 0, i);
  });
  return out;
}
