// Sound: unpacks each receiver's stream and hands it to the mixer on the audio thread.
import { playhead, rateOf, timeOf } from './clock.js';
import { store } from './state.js';
import { $, ICON, toast } from './util.js';
import type { Listener } from './link.js';
import type { AudioFrame } from './protocol.js';
import type { Report, Samples, ToMixer } from './types/mixer.js';

/** The number of a receiver of ours. One that doesn't run has none, and then there is nothing to be found under it. */
export type Rid = number | null | undefined;
/** The sound of one receiver. */
export type Stream = {
  id: number, stream: number, rate: number,
  /** Where the next frame should begin, in samples of the radio in this epoch, and the moment of the last one. */
  next: number, epoch: number, ms: SignalMs | null,
  left: number, right: number, wide: number,
  kept: Samples, written: number,
  edge: number | null, stereoAt: ClockMs, apart: boolean,
};
type Tape = { since: number, add(samples: Samples, side: Samples | null, r: number, lost: number): void, end(): Promise<void> };
type Reel<T> = { of: T, two: boolean };

let context: AudioContext | null = null, mixer: AudioWorkletNode | null = null, master: GainNode | null = null, out: AudioNode | null = null, starting: Promise<void> | null = null;
let speaker: HTMLAudioElement | null = null; // on phones, an element that all sound goes through instead of straight out
let wanted = false; // whether the person wants sound, whatever the phone does with it
const streams = new Map<number, Stream>(); // by the stream number from the server
const byId = new Map<Rid, Stream>();       // by our receiver's
const recorders = new Map<Rid, (ms: SignalMs | null, samples: Samples, rate: number) => void>();
const tapes = new Map<Rid, Tape>();        // receivers being saved to a file
/** What the mixer last said about each receiver: seconds waiting, dropouts, place in a loop. */
export const reports = new Map<Rid, Report>();

export const isOn = (): boolean => context?.state === 'running' && !!mixer && !speaker?.paused;
/** Someone turned the sound on and not off again, though it may be silent for now. */
export const wantsSound = (): boolean => wanted && !!mixer;
/** Phones stop sound that doesn't come from an element when the screen locks, and show controls only
 *  for one that does. Elsewhere it would only add delay. */
const needsElement = (): boolean => !!navigator.mediaSession && matchMedia('(pointer: coarse)').matches;

async function start(): Promise<void> {
  // On a page that isn't secure Chrome has the one and not the other.
  if (!globalThis.AudioWorkletNode || !('audioWorklet' in BaseAudioContext.prototype)) {
    throw new Error(isSecureContext
      ? 'This browser can\'t play the radio\'s sound. A recent Firefox, Chrome or Safari can.'
      : 'Browsers play live sound only over https:// or at localhost. Open this station with https:// at the start of its address. If that doesn\'t open, its owner has to set up https first.');
  }
  try { if (navigator.audioSession) navigator.audioSession.type = 'playback'; } catch { /* then as the phone likes */ }
  context = new AudioContext();
  context.onstatechange = follow;
  master = context.createGain();
  master.gain.value = store.volume / 100;
  out = master.connect(context.createDynamicsCompressor());
  if (needsElement()) {
    const stream = context.createMediaStreamDestination();
    out.connect(stream);
    speaker = new Audio();
    speaker.srcObject = stream.stream;
    speaker.onpause = speaker.onplaying = follow;
  } else out.connect(context.destination);
  // Everything up to here has to happen within the click.
  await context.audioWorklet.addModule(new URL('./mixer-worklet.js', import.meta.url));
  mixer = new AudioWorkletNode(context, 'mixer', { numberOfInputs: 0, outputChannelCount: [2] });
  mixer.port.onmessage = ({ data }: MessageEvent<Report[]>) => { for (const r of data) reports.set(r.id, r); };
  mixer.connect(master);
  for (const s of byId.values()) { tell({ type: 'open', id: s.id, rate: s.rate }); tellLevel(s); }
}
const tell = (message: ToMixer, move?: ArrayBuffer[]) => mixer?.port.postMessage(message, move ?? []);

/** Let the element play. If it refuses even after a click, the sound goes straight out instead. */
async function play(byItself?: boolean): Promise<void> {
  try { await speaker?.play(); } catch (e) {
    if (byItself || e instanceof Error && e.name === 'AbortError' || !speaker || !out || !context) return;
    speaker.onpause = speaker.onplaying = null;
    speaker.srcObject = null;
    speaker = null;
    out.disconnect();
    out.connect(context.destination);
  }
}
/** Turn the sound on or off. Must follow a click the first time. `byItself` is without anybody asking
 *  for it just now, and then a refusal is no news. */
export async function listen(on: boolean, byItself?: boolean): Promise<void> {
  wanted = on;
  try {
    if (on) {
      starting ??= start();
      await Promise.all([starting, context?.resume(), play(byItself)]);
    }
    // They may have thought better of it meanwhile.
    if (!wanted) { speaker?.pause(); await context?.suspend(); }
  } catch (e) {
    if (!byItself) {
      wanted = false;
      context?.close().catch(() => {});
      starting = context = mixer = master = out = speaker = null;
      toast(e instanceof Error && e.message ? e.message : 'The sound could not start. Try reloading the page.');
    }
  }
  follow();
}
let shown = false, tellOthers: (on: boolean) => void = () => {};
/** The button says what is true, whoever started or stopped the sound. */
function follow(): void {
  const on = isOn();
  if (on === shown) return;
  shown = on;
  face(on);
  tellOthers(on);
}
/** `fn` is called with whether there is sound, each time that changes. */
export function onListening(fn: (on: boolean) => void): void { tellOthers = fn; }
let plays = false; // whether any receiver can be heard
function face(on: boolean): void {
  $('sound').setAttribute('aria-pressed', on);
  $('sound').innerHTML = on ? ICON.pause + sounds() : ICON.play + 'Listen';
}
const sounds = (): string => plays ? 'Listening' : 'Sound on';
export function setupAudio(): void {
  face(false);
  $('sound').onclick = () => listen(!isOn());
  $('vol').value = String(store.volume);
}
export function setVolume(v: number): void { if (master && context) master.gain.setTargetAtTime(v / 100, context.currentTime, .02); }

export function openStream(id: number, stream: number, rate: number): void {
  const was = byId.get(id), s: Stream = {
    id, stream, rate, next: 0, epoch: -1, ms: null, left: was?.left ?? 0, right: was?.right ?? 0, wide: was?.wide ?? 1,
    kept: new Float32Array(rate), // the last second, for drawing
    edge: null, // where the second channel ended, or null without one
    stereoAt: -Infinity,
    apart: false, // whether the mixer missed some of it
    written: 0,
  };
  streams.set(stream, s);
  byId.set(id, s);
  tell({ type: 'open', id, rate });
  tellLevel(s);
}
export function closeStream(id: number): void {
  const s = byId.get(id);
  if (!s) return;
  streams.delete(s.stream);
  byId.delete(id);
  recorders.delete(id);
  tapes.get(id)?.end();
  reports.delete(id);
  tell({ type: 'close', id });
}

export function onAudio(frame: AudioFrame): void {
  const s = streams.get(frame.stream);
  if (!s) return;
  // Positions count raw radio samples, so frames that went missing show as a gap. A replay
  // is played a little fast to catch up, which moves positions by less than a whole frame.
  const per = rateOf(frame.at.epoch) / s.rate, count = frame.samples.length, same = frame.at.epoch === s.epoch;
  const away = per ? Math.round((frame.at.sample - s.next) / per / count) : 0, longest = s.rate * .2 / count;
  const jump = !same || away < 0 || away > longest, lost = jump ? 0 : away * count;
  s.epoch = frame.at.epoch;
  s.next = frame.at.sample + count * per;
  s.ms = timeOf(frame.at);
  for (const v of frame.samples) s.kept[s.written++ % s.kept.length] = v;
  if (frame.side) s.stereoAt = performance.now();
  const side = soften(s, frame.side, count, lost || jump);
  // What is grabbed goes on to those who identify and decode it, and they want one channel.
  recorders.get(s.id)?.(s.ms, frame.samples, s.rate);
  tapes.get(s.id)?.add(frame.samples, side, s.rate, lost);
  // While the sound is off the mixer stands still and would only pile it up. What comes after that is unrelated to what it has.
  if (!mixer || context?.state !== 'running') { s.apart = true; return; }
  tell({ type: 'samples', id: s.id, samples: frame.samples, side, lost: s.apart ? 0 : lost, jump: jump || s.apart }, side ? [frame.samples.buffer, side.buffer] : [frame.samples.buffer]);
  s.apart = false;
}
const SOFT = .01; // seconds
/** The server sends the second channel when the line is good and leaves it out when it isn't, from one frame to the next. Here it comes and goes softly. */
function soften(s: Stream, side: Samples | null, count: number, apart: unknown): Samples | null {
  const n = Math.min(count, Math.round(s.rate * SOFT)), edge = s.edge;
  s.edge = side ? side[count - 1] ?? null : null;
  if (side && edge == null) for (let i = 0; i < n; i++) side[i]! *= i / n; // `n` is `count` at most
  if (side || !edge || apart) return side;
  const rest = new Float32Array(count);
  for (let i = 0; i < n; i++) rest[i] = edge * (1 - i / n);
  return rest;
}
/** Whether a receiver has two channels now. */
export const inStereo = (id: Rid): boolean => performance.now() - (byId.get(id)?.stereoAt ?? -Infinity) < 1000;
/** Seconds a receiver's sound is behind the playhead, as it is while replaying. */
export function secondsBehind(id: Rid): number { const ms = byId.get(id)?.ms; return ms == null ? 0 : (playhead() - ms) / 1000; }

/** The moment coming out of the speakers for a receiver, or undefined without sound. */
export function heardAt(id: Rid): SignalMs | undefined {
  const s = byId.get(id);
  return s?.ms == null ? undefined : s.ms - ((isOn() && reports.get(id)?.waiting) || .06) * 1000;
}
/** The last second of a receiver's sound: a ring of `kept` samples, `written` in all. */
export const soundOf = (id: Rid): Stream | undefined => byId.get(id);
export const receiverOf = (stream: number): number | undefined => streams.get(stream)?.id;

function tellLevel(s: Stream): void { tell({ type: 'level', id: s.id, left: s.left, right: s.right, wide: s.wide }); }
/** Set how loud everyone is. Solo silences the rest; a peek or a loop turns them down. */
export function mix(everyone: Listener[]): void {
  const solo = everyone.some((r) => r.solo), front = everyone.some((r) => r.inFront);
  const isSilent = (r: Listener) => r.mute || solo && !r.solo && !r.inFront;
  const now = everyone.some((r) => !isSilent(r));
  if (now !== plays) { plays = now; const words = $('sound').lastChild; if (isOn() && words) words.textContent = sounds(); }
  for (const r of everyone) {
    const s = byId.get(r.rid);
    if (!s) continue;
    const silent = isSilent(r), gain = silent ? 0 : (r.vol / 100) ** 2 * (front && !r.inFront ? .2 : 1);
    const angle = (r.pan + 1) * Math.PI / 4, left = gain * Math.cos(angle), right = gain * Math.sin(angle);
    if (left === s.left && right === s.right) continue;
    // What stands to one side is no longer as wide, or half of it would be lost there.
    s.wide = 1 - Math.abs(r.pan);
    s.left = left;
    s.right = right;
    tellLevel(s);
  }
}

const REPLAY_WAIT = 5000; // milliseconds for a replay to begin
/** Keep a receiver's sound from one moment to another, then hand it over as one piece,
 *  or null when that stretch never came. */
export function record(id: Rid, from: SignalMs, to: SignalMs, done: (samples: Samples | null, rate: number) => void): void {
  const pieces: Samples[] = [];
  const keep = (ms: SignalMs | null, samples: Samples, rate: number): void => {
    if (ms == null || ms < from - samples.length / rate * 500) return;
    if (ms < to) { pieces.push(samples.slice()); return; }
    if (!pieces.length) return; // still the sound of now, before the replay begins
    recorders.delete(id);
    const all = new Float32Array(pieces.reduce((n, p) => n + p.length, 0));
    let at = 0;
    for (const p of pieces) { all.set(p, at); at += p.length; }
    done(all, rate);
  };
  recorders.set(id, keep);
  setTimeout(() => { if (!pieces.length && recorders.get(id) === keep) { recorders.delete(id); done(null, 0); } }, REPLAY_WAIT);
}
const LONGEST_TAPE = 2 * 3600, REEL = 60; // seconds; in stereo half of the first is as much, so what was in mono for longer stays so
const pairs = (one: Int16Array<ArrayBuffer>): Int16Array<ArrayBuffer> => { const out = new Int16Array(one.length * 2); one.forEach((v, i) => { out[i * 2] = out[i * 2 + 1] = v; }); return out; };
/** Save everything a receiver plays until `stopTape`, whether or not the sound is on.
 *  `done` gets a WAV file, also when the receiver closes or the tape is full. */
export function startTape(id: Rid, done: (file: Blob | null, since: number) => void): void {
  const since = Date.now(), reels: Reel<Blob>[] = []; // full ones, in mono or stereo
  let parts: Reel<Int16Array<ArrayBuffer>>[] = [], count = 0, rate = 0, wound = 0, two = false;
  const whole = (v: number): number => Math.max(-1, Math.min(1, v)) * 32767;
  /** Browsers put large files on the disk, and what we would keep ourselves is hundreds of megabytes. */
  const wind = () => {
    const both = parts.some((p) => p.two);
    reels.push({ two: both, of: new Blob(parts.map((p) => both && !p.two ? pairs(p.of) : p.of)) });
    parts = []; wound = count;
  };
  const tape: Tape = {
    since,
    add(samples, side, r, lost) {
      if (rate && r !== rate) return void tape.end(); // another kind of sound can't go on the same tape
      rate = r;
      if (lost) { parts.push({ of: new Int16Array(lost), two: false }); count += lost; }
      if (side && (two || count < LONGEST_TAPE * rate / 2)) {
        const of = new Int16Array(samples.length * 2);
        samples.forEach((v, i) => { const s = side[i] ?? 0; of[i * 2] = whole(v + s); of[i * 2 + 1] = whole(v - s); });
        parts.push({ of, two: true });
        two = true;
      } else parts.push({ of: Int16Array.from(samples, whole), two: false });
      count += samples.length;
      if (count - wound > REEL * rate) wind();
      if (count * (two ? 2 : 1) > LONGEST_TAPE * rate) tape.end();
    },
    async end() {
      if (tapes.get(id) !== tape) return;
      tapes.delete(id);
      if (!count) return done(null, since);
      wind();
      // What was in mono becomes pairs if anything was in stereo, a minute at a time.
      if (two) for (const reel of reels) if (!reel.two) reel.of = new Blob([pairs(new Int16Array(await reel.of.arrayBuffer()))]);
      const channels = two ? 2 : 1;
      done(new Blob([wavHeader(count * channels, rate, channels), ...reels.map((reel) => reel.of)], { type: 'audio/wav' }), since);
    },
  };
  tapes.set(id, tape);
}
export const stopTape = (id: Rid) => tapes.get(id)?.end();
/** Seconds since a receiver's tape was started, or null when there is none. */
export function taped(id: Rid): number | null { const tape = tapes.get(id); return tape ? (Date.now() - tape.since) / 1000 : null; }
/** `count` is of all samples, of both channels together. */
function wavHeader(count: number, rate: number, channels: number): ArrayBuffer {
  const b = new DataView(new ArrayBuffer(44)), word = (at: number, s: string) => [...s].forEach((c, i) => b.setUint8(at + i, c.charCodeAt(0)));
  word(0, 'RIFF'); b.setUint32(4, 36 + count * 2, true); word(8, 'WAVEfmt ');
  b.setUint32(16, 16, true); b.setUint16(20, 1, true); b.setUint16(22, channels, true); b.setUint32(24, rate, true);
  b.setUint32(28, rate * 2 * channels, true); b.setUint16(32, 2 * channels, true); b.setUint16(34, 16, true); word(36, 'data'); b.setUint32(40, count * 2, true);
  return b.buffer;
}

/** Play a kept piece round and round in place of the live stream. */
export function loop(id: number, samples: Samples, rate: number): void {
  streams.delete(byId.get(id)?.stream ?? -1);
  tell({ type: 'loop', id, rate, samples }, [samples.buffer]);
}
