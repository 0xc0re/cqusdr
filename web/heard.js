// Everything decoded lately, from our own receivers and from what the station
// always decodes, as one log. Letters that arrive a few at a time are put together to lines.
import { MODES } from './modes.js';
import { isLive, live } from './clock.js';
import { station, store } from './state.js';

const MOST = 5000;        // for each decoder, should it find more than that before it is old
const ALL = 20_000;       // and for all of them together
const LOOK = 5000;        // milliseconds between looks for what is old
const SAME_LINE = 5000;   // milliseconds between letters of one line
const LONGEST = 240;
const SAME_PLACE = .02;   // kilohertz
let onHeard = () => {};
let logs = new Map();     // decoder -> entries, oldest first
let count = 0;
/** Goes up with every change, so that a window knows when to draw. */
export let version = 0;

/** What decoders are called, by id. */
export const NAMES = new Map(Object.entries(MODES).filter(([, m]) => m.decoder).map(([name, m]) => [m.decoder, name]));
for (const [id, name] of [['voice', 'Digital voice'], ['cwskim', 'All Morse'], ['rttyskim', 'All RTTY'], ['pskskim', 'All PSK31'], ['psk63skim', 'All PSK63'], ['gallery', 'Pictures']]) NAMES.set(id, name);
export const nameOf = (decoder) => NAMES.get(decoder) ?? decoder;

/** `fn` is told once about every message of somebody on the amateur bands who said who they are. */
export function onContact(fn) { onHeard = fn; }
const isContact = ({ topic, decoder, payload }) => topic === 'ham_contact' && payload.from && decoder !== 'voice' && decoder !== 'gallery';

/** Keep one item. Gives the entry it became or was added to, or null if there is nothing to read in it. */
export function hear(item, ms) {
  const { payload: p, decoder } = item, f = item.freq_hz / 1000;
  if (p.type !== 'stream' && p.type !== 'message' || !p.text) return null;
  rollOff();
  if (!logs.has(decoder)) logs.set(decoder, []);
  const log = logs.get(decoder), near = (e) => Math.abs(e.f - f) < SAME_PLACE;
  if (p.type === 'stream') {
    const line = log.findLast((e) => e.stream && near(e));
    if (line?.last === ms && line.piece === p.text) return line; // two of our receivers read the same signal
    if (line && !line.ended && ms >= line.last && ms - line.last < SAME_LINE && !(line.text.length > LONGEST && /\s$/.test(line.text))) {
      line.text += p.text;
      Object.assign(line, { last: ms, piece: p.text, version: ++version });
      return line;
    }
  } else {
    // Sent to our receiver and to everyone, or decoded again after going back.
    const same = log.findLast((e) => !e.stream && near(e) && e.text === p.text && Math.abs(e.ms - ms) < 300);
    if (same) return same;
    // Beacons and digital radios say the same over and over.
    const again = log.at(-1);
    if (again && !again.stream && !again.ended && near(again) && again.text === p.text && ms > again.last && ms - again.last < 30_000) {
      Object.assign(again, { last: ms, times: again.times + 1, snr: item.snr_db ?? again.snr, version: ++version });
      if (isContact(item)) onHeard(item, ms);
      return again;
    }
  }
  const e = { n: ++count, band: station.band?.id, decoder, f, ms, last: ms, text: p.text, piece: p.text, stream: p.type === 'stream', from: p.from ?? null, snr: item.snr_db ?? null, position: p.position ?? null, times: 1, version: ++version, since: isLive() ? ms : live() };
  // What was decoded before we came arrives late.
  const i = log.findLastIndex((q) => q.ms <= ms);
  log.splice(i + 1, 0, e);
  if (log.length > MOST) log.shift();
  const all = [...logs.values()];
  if (all.reduce((n, l) => n + l.length, 0) > ALL) all.reduce((a, b) => b.length > a.length ? b : a).shift();
  if (!e.stream && isContact(item)) onHeard(item, ms);
  return e;
}
/** After tuning elsewhere, or for someone who came later, what comes next is a line of its own. */
export function endLine(e) { if (e) e.ended = true; }

let looked = 0;
/** Forget what is older than the listener wants. What was found in the past, after going back, counts from
 *  when it was found, or it would be gone at once. */
export function rollOff(now) {
  if (!now && performance.now() - looked < LOOK) return;
  looked = performance.now();
  const oldest = live() - Math.max(1, store.rollOff) * 60_000;
  for (const [id, log] of logs) {
    const left = log.filter((e) => Math.max(e.since, e.last) >= oldest);
    if (left.length === log.length) continue;
    logs.set(id, left);
    version++;
  }
}

/** The owner cleared what the station keeps, and so this page lets go of it, too. */
export function forgetHeard() { logs = new Map(); version++; }
/** What one station sent, on any band, the latest first. */
export const heardFrom = (call) => [...logs.values()].flat().filter((e) => e.from === call).sort((a, b) => b.ms - a.ms || b.n - a.n);

const here = (e) => e.band === station.band?.id;
/** What was heard on this band, oldest first. */
export const heard = () => [...logs.values()].flat().filter(here).sort((a, b) => a.ms - b.ms || a.n - b.n);
/** Those that went on after a moment, the oldest first within each decoder. A line is shorter than two minutes. */
export function heardSince(ms) {
  const out = [];
  for (const log of logs.values()) for (let i = log.length - 1; i >= 0 && log[i].ms > ms - 120_000; i--) if (log[i].last >= ms && here(log[i])) out.push(log[i]);
  return out.reverse();
}
export const everything = () => [...logs.values()].flat().sort((a, b) => a.ms - b.ms || a.n - b.n);
