// Receivers at the server's end. Anything that listens (a window, a peek, a grabbed clip)
// is a "listener" here: it has a mode, frequency and filter, and gets sound and text back.
import { send, on } from './connection.js';
import { fits, forget, heardFrom, isBeside, isElsewhere, lost, refused } from './elsewhere.js';
import { closeStream, mix, openStream } from './audio.js';
import { MODES, isVoice, kindOf, pass } from './modes.js';
import { station, store } from './state.js';
import { aboutStaying } from './stay.js';
import { wantsStereo } from './stereo.js';
import { toast } from './util.js';
import type { FromElsewhere } from './elsewhere.js';
import type { Entry } from './heard.js';
import type { ModeName } from './modes.js';
import type { Clarity, Decoded, RxSpec } from './protocol-types.js';

/** Whatever listens: the receiver in a window, a peek or a grabbed clip. Those who make one fill in the first lines;
 *  the rest comes and goes while it runs. What elsewhere.ts keeps on it is described there. */
export type Listener = FromElsewhere & {
  mode: ModeName, f: Khz, bw: Khz, vol: number, pan: number,
  /** It is there to write, and not to be heard. */
  reads: boolean,
  /** How the sound is cleaned. `clarity` is the one bar for all of it, or -1 if they were set apart. */
  fx: Clarity & { clarity: number },
  /** Only the gaps are silent; what counts for the mixer; and that it turns the others down. */
  quiet?: boolean, mute?: boolean, solo?: boolean, inFront?: boolean,
  /** Its window. Without one it gets neither captions nor stereo. */
  el?: HTMLElement,
  /** That window was removed. */
  gone?: boolean,
  /** What the listener chose, if they did. */
  stereo?: boolean | undefined, nocc?: boolean | undefined,

  /** Its number at the server while it runs there. */
  rid?: number | null,
  running?: boolean, stopped?: string,
  /** The server's receiver was given back, though the sound goes on here. */
  released?: boolean,
  /** What the server was told last, as JSON, and in which mode and whether with captions it was opened. */
  sent?: string, openedMode?: ModeName, captioned?: boolean,
  /** The timer until the next change is told. */
  telling?: number,
  heard?: { snr: number, active: boolean, since: ClockMs },

  /** The mode is digital voice, and who talks there says who it is, or ''. */
  digital?: boolean, talker?: string,
  /** What it does with each item that was decoded for it, and with the entry that this became. */
  onDecoded?: (item: Decoded & { at_ms: SignalMs }, entry: Entry | null) => void,

  onOpened?: () => void, onStopped?: (why: string) => void,
  /** True if it says so itself. */
  onTrouble?: (message: string) => unknown,
};

const listeners = new Map<number, Listener>();
let nextId = 1;
const RAW = { noise: 0, tone: 0, level: 0, whistle: false };
const EVEN = 60; // how much a voice is evened out at least, for those who want it for all of them

export function specOf(l: Listener): RxSpec {
  const [lo, hi] = pass(l), { noise, tone, level, whistle } = l.reads || MODES[l.mode].digital ? RAW : l.fx, hz = (khz: Khz): Hz => Math.round(khz * 1e5) / 100;
  const even = store.even && isVoice(l.mode) && !l.reads && !MODES[l.mode].digital ? Math.max(level, EVEN) : level;
  return {
    freq_hz: hz(l.f), mode: kindOf(l), low_hz: hz(lo - l.f), high_hz: hz(hi - l.f),
    quiet_gaps: !!l.quiet && !MODES[l.mode].digital, clarity: { noise: Math.round(noise), tone: Math.round(tone), level: Math.round(even), whistle }, stereo: wantsStereo(l),
  };
}

/** Captions are for the windows, not for a quick peek or a grabbed piece. */
const captions = (l: Listener): boolean => !!l.el && !l.nocc && !l.reads && station.features.has('captions');

export function startListening(l: Listener): void {
  lost(l);
  l.rid = nextId++;
  l.stopped = '';
  l.running = false;
  const spec = specOf(l);
  l.sent = JSON.stringify(spec);
  l.openedMode = l.mode;
  l.captioned = captions(l);
  listeners.set(l.rid, l);
  send('open', { id: l.rid, spec, decoder: l.reads ? MODES[l.mode].decoder ?? null : l.captioned ? 'captions' : null });
}
export function stopListening(l: Listener): void {
  if (l.rid == null) return;
  forget(l);
  clearTimeout(l.telling);
  l.telling = 0;
  listeners.delete(l.rid);
  closeStream(l.rid);
  if (!l.released) send('close', { id: l.rid });
  l.rid = null;
  mixAll();
}
/** Tell the server about a change, a few times a second at most. */
export function retune(l: Listener): void {
  if (l.telling) return;
  l.telling = setTimeout(() => {
    l.telling = 0;
    // A different mode may need another decoder, and captions do, which only a new receiver can get. That
    // would hang up on other places, which then can't be asked again at once. Between voices nothing else is needed.
    const on = isElsewhere(l), mode = l.openedMode !== l.mode && !(on && fits(l)), words = l.captioned !== captions(l) && !on;
    if (l.rid == null || mode || words) { stopListening(l); return startListening(l); }
    l.openedMode = l.mode;
    const spec = specOf(l), text = JSON.stringify(spec);
    if (text === l.sent) return;
    l.sent = text;
    send('change', { id: l.rid, spec });
  }, 60);
}
/** With a place on each side it stands in the middle, wherever it is among the others. */
export const mixAll = (): void => mix([...listeners.values()].map((l) => isBeside(l) ? { ...l, pan: 0 } : l));
export function again(l: Listener, seconds: number): void { if (l.rid != null) send('again', { id: l.rid, seconds }); }
/** Telling the server the same settings again ends a replay. */
export function endReplay(l: Listener): void { if (l.rid != null && l.sent) send('change', { id: l.rid, spec: JSON.parse(l.sent) as RxSpec }); } // made of one above

/** After a new connection the server knows nothing about us: open everything again. */
export function relink(): void {
  for (const l of [...listeners.values()]) {
    if (l.released || l.rid == null) continue;
    listeners.delete(l.rid);
    closeStream(l.rid);
    startListening(l);
  }
}
/** Give the server's receiver back while the sound we already have goes on playing here. */
export function release(l: Listener): void {
  l.released = true;
  if (l.rid != null) send('close', { id: l.rid });
}

function halt(l: Listener, why: string): void {
  forget(l);
  if (l.rid != null) { listeners.delete(l.rid); closeStream(l.rid); }
  l.rid = null;
  l.running = false;
  l.stopped = why;
  l.onStopped?.(why);
  mixAll();
}
on('opened', (m) => {
  const l = listeners.get(m.id);
  if (!l) return;
  openStream(m.id, m.audio, m.audio_rate);
  l.running = true;
  l.onOpened?.();
  mixAll();
});
on('elsewhere', (m) => {
  const l = listeners.get(m.id);
  if (!l) return;
  heardFrom(l, m);
  if (!isElsewhere(l)) retune(l); // captions may have waited for this
});
on('levels', (m) => {
  for (const { id, snr_db, active } of m.levels) { const l = listeners.get(id); if (l) l.heard = { snr: snr_db, active, since: performance.now() }; }
});
const refusedTo: ((why: string, l: Listener | undefined) => void)[] = [];
/** `fn` is told why which receiver gets no captions. */
export function onRefused(fn: (why: string, l: Listener | undefined) => void): void { refusedTo.push(fn); }
const tellers: ((words: string) => boolean)[] = [];
/** `fn` is given what the server says about nothing in particular, and returns true when it said it itself. */
export function onTold(fn: (words: string) => boolean): void { tellers.push(fn); }
on('no_captions', (m) => { for (const tell of refusedTo) tell(m.why, listeners.get(m.id)); });
on('closed', (m) => { const l = listeners.get(m.id); if (l && !l.released) halt(l, m.why); });
on('error', (m) => {
  if (aboutStaying(m.message)) return;
  if (m.about == null && tellers.some((fn) => fn(m.message))) return;
  const l = m.about == null ? undefined : listeners.get(m.about);
  if (l?.elsewhere?.now) { if (l.elsewhere.asked) refused(l); } else if (l) forget(l); // it was not begun
  if (l && !l.running) halt(l, m.message); else if (l?.onTrouble?.(m.message) === true) return; // it says so itself
  toast(m.message);
});
export const listenerOf = (id: number): Listener | undefined => listeners.get(id);
