// What the server can see on the band, kept with its time so going back shows what was there.
import { epoch, playhead, timeOf } from './clock.js';
import { MODES, modeFor, usual, type ModeName } from './modes.js';
import { station } from './state.js';
import { perPixel } from './view.js';
import { aboveNoise, levelsNow } from './waterfall.js';
import { mhz, tap } from './util.js';
import type { ServerOf } from './connection.js';
import type { Mode } from './protocol-types.js';

/** Something that can be seen on the band, in kilohertz. The server's has the same name in protocol-types.ts and is in hertz. */
export type Signal = {
  f: Khz, lo: Khz, hi: Khz,
  /** Decibels above the noise. */
  snr: number,
  /** The server's words for how to hear and to read it: see modeFor(). */
  mode: Mode | null, decoder: string | null,
  /** A name it is known by, and why the server takes it for that. */
  name: string | null, why: string[],
};
/** How a signal did lately: see lately(). `known` is in milliseconds. */
export type Lately = { mean: number, spread: number, share: number, known: number };

const KEEP = 900;
let snapshots: { ms: SignalMs, list: Signal[] }[] = [];

export function onSignals(m: ServerOf<'signals'>): void {
  const ms = timeOf(m.at);
  if (ms == null) return;
  // Nobody can open what lies outside the band, though the radio may hear it.
  const { lo, hi } = station.band ?? { lo: 0, hi: Infinity };
  const list: Signal[] = m.signals.filter((s) => s.freq_hz >= lo * 1000 && s.freq_hz <= hi * 1000).map((s) => ({
    f: s.freq_hz / 1000, lo: (s.freq_hz + s.low_hz) / 1000, hi: (s.freq_hz + s.high_hz) / 1000,
    snr: s.snr_db, mode: s.mode, decoder: s.decoder, name: s.name, why: s.why,
  }));
  const i = snapshots.findLastIndex((q) => q.ms <= ms);
  const same = snapshots[i];
  if (same?.ms === ms) same.list = list; else snapshots.splice(i + 1, 0, { ms, list });
  if (snapshots.length > KEEP) snapshots.shift();
  lookForChart();
}
export function forgetSignals(): void { snapshots = []; charts.clear(); }

/** How many lists have come for this band so far. */
export const listed = (): number => snapshots.length;

export function signalsAt(ms: SignalMs): Signal[] {
  // The list for a moment is sent a little after it, so look slightly ahead.
  return (snapshots.findLast((q) => q.ms <= ms + 1500) ?? snapshots[0])?.list ?? [];
}
export const signals = (): Signal[] => signalsAt(playhead());

// ---------- how good something is to listen to ----------
const LATELY = 30_000, JUDGED = 10_000; // how far back to look, and how long it takes to tell hum from talk
const LEAST_SPREAD = .4; // dB. On recordings hum stays below .3 and people above .5
const CLEAR = 8;         // dB over the noise
const WEAK = 6, SELDOM = .3;
const PAUSE = 2.5;       // dB. A voice stays listed while it pauses, but only as strong as the noise
const NAMED = 6;         // dB that a name is worth

/** How a signal did in the last half minute: its mean strength, how much that varied, for how long it is
 *  known, and the share of the time it was there. Right at the start that is simply what it is now. */
export function lately(s: Pick<Signal, 'f' | 'snr' | 'mode' | 'decoder'>, now: SignalMs = playhead()): Lately {
  const near = s.mode === 'cw' ? .1 : 1, seen: number[] = [];
  let lists = 0, since = now;
  for (let i = snapshots.length - 1, one; (one = snapshots[i]) && one.ms > now - LATELY; i--) {
    const { ms, list } = one;
    if (ms > now + 1500) continue;
    lists++;
    let best: Signal | null = null, away = near;
    for (const q of list) if (q.mode === s.mode && q.decoder === s.decoder && Math.abs(q.f - s.f) <= away) { best = q; away = Math.abs(q.f - s.f); }
    if (best) { if (best.snr >= PAUSE) seen.push(best.snr); since = ms; }
  }
  if (!seen.length) return { mean: s.snr, spread: 0, share: 1, known: 0 };
  const mean = seen.reduce((a, b) => a + b) / seen.length;
  return { mean, spread: Math.sqrt(seen.reduce((a, v) => a + (v - mean) ** 2, 0) / seen.length), share: seen.length / lists, known: now - since };
}
const isSpeech = (s: Pick<Signal, 'mode' | 'decoder'>): boolean => !s.decoder && (s.mode === 'usb' || s.mode === 'lsb');
/** Power supplies look as wide as a voice, but nobody talks that evenly, and a weak spot that hardly ever
 *  shows is nobody either. FM and AM are even by nature. */
export const isNobody = (s: Pick<Signal, 'mode' | 'decoder'>, { mean, spread, share, known }: Lately): boolean => isSpeech(s) && (known >= JUDGED && spread < LEAST_SPREAD || mean < WEAK && share < SELDOM);
/** Whether it was watched long enough to say what it is: anything for a second, and what may be hum until its
 *  strength has varied as only people's does. The shorter that took, the more it has to be. */
export const canTell = (s: Pick<Signal, 'mode' | 'decoder'>, { spread, known }: Lately): boolean => known >= (isSpeech(s) ? 2500 : 800) && (!isSpeech(s) || spread >= LEAST_SPREAD * (2 - Math.min(1, known / JUDGED)));
/** What a signal is worth to somebody who wants to hear something: more when it is strong, there most of
 *  the time and known by name, and nothing when it is only hum. */
export function worth(s: Signal): number {
  const l = lately(s);
  return isNobody(s, l) ? 0 : Math.max(.1, l.mean) * l.share + (s.name ? NAMED : 0);
}
export const isClear = (s: Signal): boolean => lately(s).mean >= CLEAR;
/** The signals that pass a test on their mode, the best to listen to first. */
export function best(test: (mode: ModeName, s: Signal) => boolean): Signal[] {
  const known = signals().filter((s) => { const m = modeFor(s); return m && test(m, s); }).map((s): [number, Signal] => [worth(s), s]);
  return known.filter(([w]) => w).sort((a, b) => b[0] - a[0]).map(([, s]) => s);
}

/** Text is read from a little more than the signal itself, which the radio must hear all of. */
export function isAtEdge(f: Khz): boolean {
  const e = epoch(), reach = e ? e.rate * (e.rate <= 500_000 ? .49 : .4) / 1000 : Infinity; // as crates/proto has it
  return Math.abs(f - (e?.center_hz ?? 0) / 1000) + 5 > reach;
}

// Weather charts have no place in the list: to the finder they are only a wide noise. But where they
// are sent is known, and so is their shape: one block of tones with nothing to either side.
const charts = new Map<Khz, { seconds: number, over: number }>(), levels = new Float32Array(16), CHART_AFTER = 4; // seconds
function lookForChart(): void {
  if (!station.decoders.has('fax')) return;
  const over = (lo: Khz, w: Khz): number => { levelsNow(lo, w, levels); return (levels[0] ?? -1) < 0 ? NaN : aboveNoise(levels.reduce((a, b) => a + b) / levels.length); };
  for (const f of usual('Weather fax')) {
    const taken = signals().some((s) => s.lo < f + 2.3 && s.hi > f + 1.5);
    const now = taken ? 0 : over(f + 1.5, .8) - Math.max(over(f - 1, 1.4), over(f + 3.2, 1.4)), c = charts.get(f);
    if (Number.isNaN(now)) charts.delete(f); // out of sight
    else charts.set(f, c ? { seconds: c.seconds + 1, over: c.over + (now - c.over) * .3 } : { seconds: 1, over: now });
  }
}
/** A weather chart that is being sent now, if there is one. */
export function chart(): Omit<Signal, 'why'> | undefined {
  const found = [...charts].find(([, c]) => c.seconds >= CHART_AFTER && c.over >= CLEAR);
  if (!found) return undefined;
  const [f, c] = found;
  return { f, lo: f + 1.5, hi: f + 2.3, snr: c.over, mode: 'usb', decoder: 'fax', name: null };
}

/** The signal under a frequency, forgiving a few pixels, now or some milliseconds before. */
export function under(f: Khz, px = 9, ago = 0): Signal | null {
  const reach = px * perPixel();
  let best: Signal | null = null, nearest = Infinity;
  for (const s of signalsAt(playhead() - ago)) {
    const miss = Math.max(s.lo - f, f - s.hi, 0), distance = miss + Math.abs((s.lo + s.hi) / 2 - f) * 1e-6;
    if (miss <= reach && distance < nearest) { nearest = distance; best = s; }
  }
  return best;
}
export function snap(mode: ModeName, f: Khz, px = 14): Signal | null {
  const near = signals().filter((s) => modeFor(s) === mode && Math.abs(s.f - f) < px * perPixel());
  return near.sort((a, b) => Math.abs(a.f - f) - Math.abs(b.f - f))[0] ?? null;
}
/** Kilohertz between the places where people meet in a mode, or 0 where they are anywhere. */
export function spacing(mode: ModeName, f: Khz): Khz {
  const { mode: sound, decoder, step } = MODES[mode];
  if (decoder && mode !== 'SSTV') return 0;
  if (sound === 'am' || sound === 'sam') return f >= 118_000 && f < 137_000 ? 25 : 1;
  if (step >= 1) return step;
  return f > 5300 && f < 5410 ? .5 : 1; // the channels of 60 m are on halves
}
/** Where a hand most likely wants to go: the round number near by. Zoomed in far enough, all between them can be reached, too. */
export function settle(mode: ModeName, f: Khz, px = 18): Khz {
  const wide = spacing(mode, f), round = Math.round(f / wide) * wide;
  if (!wide) return f;
  if (Math.abs(round - f) <= px * perPixel()) return round;
  return Math.round(f * 10) / 10;
}
export function describe(f: Khz, isOpen: (f: Khz) => boolean, s: Signal | null = under(f)): string {
  const mode = s && modeFor(s);
  if (!s) return mhz(f);
  const what = s.name ?? (mode ? MODES[mode].kind : 'signal');
  return `${what.charAt(0).toUpperCase()}${what.slice(1)}${s.why?.includes('sends HD Radio too') ? ' with HD' : ''}, ${mhz(s.f)}${mode ? isOpen(s.f) ? '. Open' : tap('. Click to open') : ''}`;
}
