// Fine traces of single signals, for the rows in Conversations: what the station sends of the places a page
// asks for, kept for a minute and drawn with time to the right and frequency upward.
import { playhead, timeOf } from './clock.js';
import { send } from './connection.js';
import { empty, tasteNow, tints } from './tones.js';
import { clamp } from './util.js';

const COLUMNS = 24, MOST = 32, WIDTHS = [50, 4000]; // as crates/proto says
const KEPT = 60_000, MOST_ROWS = 1200; // milliseconds, and rows of one key should they ever come faster
const HOLD = 400;             // milliseconds that a row may stand for, until the next one comes
const SAME_MOMENT = 40;       // milliseconds
const MEASURE_EVERY = 8;      // rows
const SWINGS = [2, 9];        // levels that the noise swings by
const NEW_FLOOR = 2.5;        // levels: with less, the colors stay as they are
const ASKS = 8;               // earlier questions that may still be answered

/** key -> { rows: [{ ms, f, wide, levels }] oldest first, floor, swing, came, edits } */
const kept = new Map();
/** serial -> the places it asked for, in its order. */
const asked = new Map();
let serial = 0;
let wanted = [], told = []; // what the page wants, and what the station knows of; null when it has to hear again

/** Ask for traces of these places: [{ key, f, wide }], f in kilohertz and wide in hertz. None ends it. */
export function wantTraces(spots) {
  const next = new Map();
  for (const { key, f, wide } of spots) {
    if (next.size >= MOST) break;
    if (Number.isFinite(f) && Number.isFinite(wide)) next.set(key, { key, f, wide: clamp(wide, ...WIDTHS) });
  }
  wanted = [...next.values()];
  tell();
  tidyTraces();
}
/** A place that moves by less than a column isn't worth another question. */
const same = (a, b) => !!a && Math.abs(a.f - b.f) * 1000 < b.wide / COLUMNS && Math.abs(a.wide - b.wide) < b.wide / COLUMNS;
function tell() {
  if (told && told.length === wanted.length && wanted.every((w) => same(told.find((t) => t.key === w.key), w))) return;
  serial = (serial + 1) >>> 0;
  if (!send('traces', { serial, spots: wanted.map(({ f, wide }) => ({ freq_hz: f * 1000, width_hz: wide })) })) return;
  told = wanted;
  asked.set(serial, wanted);
  if (asked.size > ASKS) asked.delete(asked.keys().next().value);
}
/** The connection is new, and the station knows of nothing. */
export function askTracesAgain() { told = []; tell(); }

/** One more row for each place of a question. */
export function onTrace({ stream, at, levels }) {
  const spots = asked.get(stream), ms = timeOf(at);
  if (!spots || ms == null) return;
  spots.forEach(({ key, f, wide }, i) => {
    const row = levels.subarray(i * COLUMNS, (i + 1) * COLUMNS);
    if (row.length === COLUMNS && row.some((v) => v)) keep(key, { ms, f, wide, levels: row }); // zeros: the radio doesn't cover it
  });
}
function keep(key, row) {
  if (!kept.has(key)) kept.set(key, { rows: [], floor: 0, swing: 5, came: 0, edits: 0 });
  const t = kept.get(key), { rows } = t;
  let i = rows.length;
  while (i && rows[i - 1].ms > row.ms - SAME_MOMENT) i--;
  // After going back in time the same moments come again.
  const again = i < rows.length && rows[i].ms < row.ms + SAME_MOMENT;
  if (i < rows.length) t.edits++;
  rows.splice(i, again ? 1 : 0, row);
  if (rows[0].ms < row.ms - KEPT || rows.at(-1).ms > row.ms + KEPT || rows.length > MOST_ROWS) t.rows = rows.filter((r) => Math.abs(r.ms - row.ms) <= KEPT).slice(-MOST_ROWS);
  if (t.came++ % MEASURE_EVERY === 0) measure(t);
}

const counts = new Uint32Array(256);
/** The noise of a place: what its quiet parts and moments were at in the last minute, however much of it a signal fills. */
function measure(t) {
  counts.fill(0);
  for (const { levels } of t.rows) for (const v of levels) counts[v]++;
  const total = t.rows.length * COLUMNS, at = (part) => {
    let seen = 0, level = 0;
    while (level < 255 && (seen += counts[level]) < total * part) level++;
    return level;
  };
  // From the lower side of a bell curve, which signals don't reach: its width, and with that its middle.
  const fifth = at(.2);
  t.swing = clamp((fifth - at(.05)) / .8, ...SWINGS);
  t.floor = fifth + .84 * t.swing;
}

const pictures = new WeakMap(); // canvas -> what is drawn on it
/** Draw the trace of `key` from one moment to another over all of a canvas, in its own pixels. The caller gives it
 *  its size, and only when that changes, as setting it wipes it. False when there is nothing, and then it is clear. */
export function drawTrace(canvas, key, from, to) {
  const { width: w, height: h } = canvas, t = kept.get(key), pen = canvas.getContext('2d');
  let was = pictures.get(canvas);
  if (!t?.rows.length || !w || !h || !(to > from) || t.rows[0].ms > to || t.rows.at(-1).ms + HOLD < from) {
    if (was) { pen.clearRect(0, 0, w, h); pictures.delete(canvas); }
    return false;
  }
  const { rows } = t, { f, wide } = rows.at(-1), taste = tasteNow();
  let step = (to - from) / w;
  if (was && (was.key !== key || was.w !== w || was.h !== h || was.edits !== t.edits || was.f !== f || was.wide !== wide
    || Math.abs(was.step / step - 1) * w > .5 || was.ramp !== taste.ramp || Math.abs(was.taste - taste.at) > .04 || Math.abs(was.floor - t.floor) > NEW_FLOOR)) was = null;
  if (was) step = was.step;
  const end = Math.floor(to / step), by = was ? end - was.end : w;
  if (was && (by < 0 || by >= w)) was = null;
  const now = was ?? { key, w, h, f, wide, step, edits: t.edits, ramp: taste.ramp, taste: taste.at, floor: t.floor, colors: tints(t.floor, t.swing), last: 0 };
  // What was drawn after the newest row then is drawn again, as there may be more by now.
  const first = was ? Math.max(end - w + 1, Math.min(was.end + 1, Math.floor(was.last / step))) : end - w + 1;
  const last = rows[Math.max(0, after(rows, to) - 1)].ms;
  if (was && !by && last === was.last) return true;
  if (was && by) {
    pen.globalCompositeOperation = 'copy';
    pen.drawImage(canvas, -by, 0);
    pen.globalCompositeOperation = 'source-over';
  }
  if (first <= end) paint(pen, now, rows, first, end, to);
  Object.assign(now, { end, last });
  pictures.set(canvas, now);
  return true;
}
/** How many rows there are up to a moment. */
function after(rows, ms) {
  let a = 0, b = rows.length;
  while (a < b) { const m = (a + b) >> 1; if (rows[m].ms <= ms) a = m + 1; else b = m; }
  return a;
}
const line = new Float32Array(COLUMNS);
function paint(pen, { w, h, f, wide, step, colors }, rows, first, end, to) {
  const n = end - first + 1, image = pen.createImageData(n, h), pixels = new Uint32Array(image.data.buffer);
  for (let x = 0; x < n; x++) {
    const since = (first + x) * step, till = Math.min(to, since + step);
    let i = after(rows, till) - 1, many = 0;
    if (i >= 0 && rows[i].ms >= since) {
      // Several rows in one column: their middle, or noise would come out brighter the longer the time shown.
      line.fill(0);
      for (; i >= 0 && rows[i].ms >= since; i--, many++) add(rows[i], f, wide);
    } else if (i >= 0 && since - rows[i].ms < HOLD) { line.fill(0); add(rows[i], f, wide); many = 1; }
    for (let y = 0; y < h; y++) {
      let color = empty;
      if (many) {
        const p = clamp((h - y - .5) / h * COLUMNS - .5, 0, COLUMNS - 1), k = Math.min(COLUMNS - 2, Math.floor(p));
        color = colors[clamp(Math.round((line[k] + (line[k + 1] - line[k]) * (p - k)) / many), 0, 255)];
      }
      pixels[y * n + x] = color;
    }
  }
  pen.putImageData(image, w - n, 0);
}
/** Add a row to the line, where its frequencies lie now. What it doesn't reach takes its edge. */
function add(row, f, wide) {
  if (row.f === f && row.wide === wide) { for (let k = 0; k < COLUMNS; k++) line[k] += row.levels[k]; return; }
  const low = (f - row.f) * 1000 + (row.wide - wide) / 2;
  for (let k = 0; k < COLUMNS; k++) line[k] += row.levels[clamp(Math.floor((low + (k + .5) * wide / COLUMNS) / row.wide * COLUMNS), 0, COLUMNS - 1)];
}

/** Let go of keys that had nothing for as long as anything is kept. */
export function tidyTraces() {
  const ms = playhead();
  for (const [key, { rows }] of kept) if (rows.at(-1).ms < ms - KEPT || rows[0].ms > ms + KEPT) kept.delete(key);
}
/** Another band, or somebody else at this page. Whoever draws asks again. */
export function forgetTraces() {
  kept.clear();
  asked.clear();
  if (told?.length) told = null;
  wanted = [];
}
