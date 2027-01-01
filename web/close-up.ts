// What a receiver window has to draw from: fine rows around its signal, and its sound,
// both lined up with what is being heard.
import { playhead, timeOf } from './clock.js';
import { ROW_MS, quietOf, sampleRow, slotOf, steady } from './history.js';
import { colorFor, floorNow } from './waterfall.js';
import { heardAt, receiverOf, soundOf } from './audio.js';
import { listenerOf } from './link.js';
import { clamp } from './util.js';
import type { Stream } from './audio.js';
import type { Listener } from './link.js';
import type { RowFrame } from './protocol.js';

const KEPT = 360;            // rows, 18 seconds
const SWINGS: [number, number] = [3, 7]; // levels that the noise in these rows swings by. A voice may fill much of one, so not more
const LATE = 130;            // milliseconds a row may take to get here

/** A fine row: `width` kilohertz to a column, the noise in it, and by how much that swings. */
type FineRow = { ms: SignalMs, lo: Khz, width: Khz, levels: Uint8Array, floor: number, swing: number };
/** The fine rows of a receiver, the newest first, and the moment that was shown last. */
export type Near = { rows: FineRow[], floor: number | null, swing: number | null, shown?: SignalMs, drawn?: ClockMs };
/** What there is to draw of a receiver, by its number at the server. */
export type Watched = { near?: Near, rid?: number | null };
/** How far the sound of one was read, in its samples, when, and how loud it is. */
type Eye = { at: number, drawn: ClockMs, loud: number };

/** One more fine row for a receiver. */
export function onCloseUp(frame: Omit<RowFrame, 'kind'>): void {
  const l: Listener & Watched | undefined = listenerOf(receiverOf(frame.stream) ?? 0), ms = timeOf(frame.at);
  if (!l || ms == null) return;
  const c = l.near ??= { rows: [], floor: null, swing: null };
  // Going back in time or to another band starts over; a replay does not touch these.
  if (c.rows.length && (ms <= c.rows[0]!.ms - ROW_MS / 2 || ms > c.rows[0]!.ms + 3000)) c.rows.length = 0;
  const row: FineRow = { ms, lo: frame.low / 1000, width: (frame.high - frame.low) / 1000 / frame.levels.length, levels: frame.levels, floor: 0, swing: 0 };
  const quiet = quietOf(frame.levels, .3);
  row.floor = c.floor = steady(c.floor, quiet);
  c.swing = steady(c.swing, clamp((quiet - quietOf(frame.levels, .08)) / .9, ...SWINGS));
  row.swing = c.swing;
  c.rows.unshift(row);
  if (c.rows.length > KEPT) c.rows.length = KEPT;
}
/** The moment to show, moving evenly even though sound and rows come in lumps. */
export function momentOf(r: Watched, now: ClockMs): SignalMs {
  const c = r.near, head = playhead();
  let want = Math.min(heardAt(r.rid) ?? Infinity, head - LATE);
  if (!c) return want;
  // Never ahead of the rows, or the newest would be made up from the one before.
  if (c.rows.length && head - c.rows[0]!.ms < 1500) want = Math.min(want, c.rows[0]!.ms - ROW_MS);
  const guess = c.shown == null ? want : c.shown + (now - c.drawn!), off = want - guess;
  // Both are set together.
  c.shown = Math.abs(off) > 400 ? want : guess + off * .05;
  c.drawn = now;
  return c.shown;
}

/** The newest row at or before a moment, as a position in `rows`. */
function rowAt(rows: FineRow[], ms: SignalMs): number {
  if (!rows.length) return -1;
  let i = clamp(Math.round((rows[0]!.ms - ms) / ROW_MS), 0, rows.length - 1); // so there always is a row
  while (i > 0 && rows[i - 1]!.ms <= ms) i--;
  while (i < rows.length - 1 && rows[i]!.ms > ms) i++;
  return i;
}

const coarse = new Map<number, Float32Array>();
/** Strengths, 0 to 1, across `out` for the part of the band from `lo`, `w` wide. Where no
 *  fine row reaches, the rows made for the whole band fill in. Returns false with nothing at all. */
export function strengths(r: Watched, ms: SignalMs, lo: Khz, w: Khz, out: Float32Array): boolean {
  const c = r.near, n = out.length, step = w / n, i = c ? rowAt(c.rows, ms) : -1;
  const row = i >= 0 && Math.abs(c!.rows[i]!.ms - ms) < 300 ? c!.rows[i]! : null; // without `c` it is -1
  const covers = row && row.lo <= lo + step && row.lo + row.width * row.levels.length >= lo + w - step;
  let any = !!row;
  if (!covers) {
    let line = coarse.get(n);
    if (!line) coarse.set(n, line = new Float32Array(n));
    any = sampleRow(slotOf(ms), lo, w, line) || any;
    const floor = floorNow();
    for (let x = 0; x < n; x++) out[x] = line[x]! < 0 ? 0 : colorFor(line[x]! - floor); // it is as long as `out`
  }
  if (!row) return any;
  const { levels } = row, last = levels.length - 1, scale = step / row.width, first = (lo - row.lo) / row.width;
  for (let x = Math.max(0, Math.ceil(-first / scale)); x < n; x++) {
    const a = first + x * scale;
    if (a > last) break;
    let v = 0; // from no place beyond `last`
    if (scale > 1) for (let k = Math.floor(a), end = Math.min(last + 1, a + scale); k < end; k++) v = Math.max(v, levels[k]!);
    else { const p = Math.max(0, a - .5), k = Math.min(last, Math.floor(p)); v = levels[k]! + (levels[Math.min(last, k + 1)]! - levels[k]!) * (p - k); }
    out[x] = colorFor(v - row.floor, row.swing);
  }
  return true;
}

/** The latest piece of sound, scaled so that quiet and loud signals fill the picture alike.
 *  `out` is filled with samples ending at what is heard now; returns false in silence. */
export function sound(r: Watched, seconds: number, out: Float32Array, now: ClockMs): boolean {
  const s: Stream & { eye?: Eye } | undefined = soundOf(r.rid);
  if (!s) return false;
  // Sound comes 40 ms at a time. Read it at an even pace, a little behind.
  const want = s.written - s.rate * .06, c = s.eye ??= { at: want, drawn: now, loud: .05 };
  const guess = c.at + (now - c.drawn) / 1000 * s.rate, off = want - guess;
  c.at = Math.min(s.written, Math.abs(off) > s.rate * .2 ? want : guess + off * .08);
  c.drawn = now;
  const from = Math.floor(c.at) - Math.floor(seconds * s.rate), step = seconds * s.rate / out.length, size = s.kept.length;
  if (from < 0) return false;
  let peak = 0;
  for (let i = 0; i < out.length; i++) {
    const p = from + i * step, k = Math.floor(p), a = s.kept[k % size]!, b = s.kept[(k + 1) % size]!; // it goes round
    out[i] = a + (b - a) * (p - k);
    peak = Math.max(peak, Math.abs(out[i]!));
  }
  c.loud = Math.max(.02, peak > c.loud ? c.loud + (peak - c.loud) * .4 : c.loud * .995);
  for (let i = 0; i < out.length; i++) out[i] = clamp(out[i]! / c.loud * .9, -1, 1);
  return peak > .0005;
}
