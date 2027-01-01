// Which voices have a lane in Conversations. A lane is known by its frequency and mode and stays through
// pauses, so that nothing moves under a hand: they stand in order of frequency, and none is taken for another.
import { MODES, isVoice, modeFor, pass } from './modes.js';
import { saidNear } from './said.js';
import { canTell, isNobody, lately, signalsAt, worth } from './signals.js';
import type { ModeName } from './modes.js';
import type { Receiver } from './receivers.js';
import type { Lately, Signal } from './signals.js';

export type Lane = {
  id: number, mode: ModeName, f: Khz, lo: Khz, hi: Khz, name: string | null,
  /** The signal it was last, and the receiver that is there. */
  s: Signal | null, r: Receiver | null,
  first: SignalMs, last: SignalMs,
  /** Since when it has been hum, and since when it is beside its place. */
  hum: SignalMs | null, away: SignalMs | null,
  /** It has had its place among the lanes. Or nobody ever was there, and it goes. */
  placed?: boolean, empty?: boolean,
};

/** Milliseconds: how long one stays that isn't heard any more, and one that turned out to be hum. */
const GONE = 180_000, HUM = 5000;
const HOLD = 5000;               // that a change has to last before it shows
const AWAY = 20_000;             // after so much silence somebody else may have the place
export const FAR = .6;           // kilohertz within which it is the same one
const LOOK_BACK = 60_000, STEP = 4000; // what is looked through when the view opens, and how closely
let lanes: Lane[] = [], count = 0, seen: SignalMs = -Infinity;

/** The lanes, going up the band. */
export const allLanes = (): Lane[] => lanes;
export const forgetLanes = (): void => { lanes = []; seen = -Infinity; };

/** Whether somebody talks there. AM on shortwave is broadcasts, and higher up it is aircraft. */
const talks = (mode: ModeName | null, f: Khz): boolean => !!mode && (isVoice(mode) || f > 30_000 && (mode === 'AM' || mode === 'SAM'));
/** A receiver of ours gets a lane whatever it is on, if what it hears can be written down there. */
const isEar = (r: Receiver): boolean => r.mode !== 'CW' && !r.reads;
const isHum = (s: Signal, l: Lately): boolean => isNobody(s, { ...l, mean: Infinity });

function see(l: Lane, s: Signal, now: SignalMs): void {
  l.s = s;
  l.last = now;
  l.first = Math.min(l.first, now);
  if (s.name) l.name = s.name;
  if (l.r) return;
  // It holds still while what is measured wobbles.
  if (Math.abs(s.f - l.f) <= Math.max(.03, (s.hi - s.lo) * .16)) l.away = null;
  else if (now - (l.away ??= now) >= HOLD) Object.assign(l, { f: s.f, lo: s.lo, hi: s.hi, away: null } satisfies Partial<typeof l>);
}
const make = (mode: ModeName, f: Khz, lo: Khz, hi: Khz, now: SignalMs): Lane => ({ id: ++count, mode, f, lo, hi, name: null, s: null, r: null, first: now, last: now, hum: null, away: null });

/** Bring the lanes up to a moment. `most` is how many there may be. While `held`, none comes or goes.
 *  Returns how many more there would be. */
export function follow(now: SignalMs, receivers: Receiver[], most: number, held: boolean): number {
  if (seen === -Infinity) for (let t = now - LOOK_BACK; t < now; t += STEP) look(t);
  seen = now;
  const waiting = look(now, held);
  own(receivers, now);
  lanes.sort((a, b) => a.f - b.f || a.id - b.id);
  if (held) return waiting.length;
  lanes = lanes.filter((l) => l.r || !(l.hum && now - l.hum > HUM) && now - l.last < GONE && l.first - now < GONE);
  return waiting.length + limit(now, most);

  function look(t: SignalMs, still?: boolean): Lane[] {
    const list = signalsAt(t).filter((s) => talks(modeFor(s), s.f)), free = new Set(list), left = new Set(lanes), pairs: [far: Khz, l: Lane, s: Signal][] = [];
    for (const l of lanes) for (const s of list) { const d = Math.abs(s.f - (l.s?.f ?? l.f)); if (d < FAR && (l.r || modeFor(s) === l.mode)) pairs.push([d, l, s]); }
    for (const [, l, s] of pairs.sort((a, b) => a[0] - b[0])) {
      if (!free.has(s) || !left.has(l)) continue;
      free.delete(s);
      left.delete(l);
      if (isHum(s, lately(s, t))) l.hum ??= t; else { l.hum = null; see(l, s, t); }
    }
    const fresh: Lane[] = [];
    for (const s of free) {
      const how = lately(s, t), mode = modeFor(s);
      // Two of the finder's for one voice don't get two lanes.
      if (!mode || !canTell(s, how) || isNobody(s, how) || lanes.some((l) => Math.abs(l.f - s.f) < FAR)) continue;
      const l = make(mode, s.f, s.lo, s.hi, t);
      see(l, s, t);
      if (still) fresh.push(l); else lanes.push(l);
    }
    return still ? fresh : [];
  }
}

function own(receivers: Receiver[], now: SignalMs): void {
  const open = receivers.filter((r) => !r.gone && isEar(r));
  for (const l of lanes) if (l.r && !(open.includes(l.r) && fits(l, l.r))) {
    // Tuned along where nobody is, its lane goes with it.
    if (open.includes(l.r) && !l.s && !lanes.some((q) => !q.r && fits(q, l.r!))) continue;
    l.r = null;
    // Where nobody ever was, nothing of it stays, or it would look like one more voice.
    if (!l.s && !saidNear(l.f, FAR).length) { l.empty = true; continue; }
    if (l.s) Object.assign(l, { mode: modeFor(l.s) ?? l.mode, f: l.s.f, lo: l.s.lo, hi: l.s.hi } satisfies Partial<typeof l>); else l.last = now;
  }
  lanes = lanes.filter((l) => !l.empty);
  for (const r of open) {
    let l = lanes.find((q) => q.r === r) ?? lanes.filter((q) => !q.r && fits(q, r)).sort((a, b) => Math.abs(a.f - r.f) - Math.abs(b.f - r.f))[0];
    if (!l) { lanes.push(l = make(r.mode, r.f, 0, 0, now)); }
    const [lo, hi] = pass(r);
    Object.assign(l, { r, f: r.f, mode: r.mode, lo, hi } satisfies Partial<typeof l>);
  }
}
const fits = (l: Lane, r: Receiver): boolean => Math.abs((l.s?.f ?? l.f) - r.f) < FAR;

/** With too many, those who are heard most stay. Who has a lane keeps it until there is a long silence. */
function limit(now: SignalMs, most: number): number {
  const rank = (l: Lane): number => l.r ? Infinity : (now - l.last < AWAY ? 1000 : 0) + (l.placed ? 500 : 0) + (l.s ? worth(l.s) : 0);
  const over = lanes.length - most;
  if (over > 0) {
    const order = new Map(lanes.map((l) => [l, rank(l)])); // of all of them
    lanes = lanes.sort((a, b) => order.get(b)! - order.get(a)!).filter((l, i) => i < most || l.r);
  }
  for (const l of lanes) l.placed = true;
  lanes.sort((a, b) => a.f - b.f || a.id - b.id);
  return Math.max(0, over);
}

/** What to open for a lane: its signal, or the same place in the same mode. */
export const signalOf = (l: Lane): Pick<Signal, 'f' | 'mode' | 'decoder'> => l.s && !l.r ? l.s : { f: l.f, mode: MODES[l.mode].mode, decoder: null };
