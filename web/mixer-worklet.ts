// Runs on the audio thread. Mixes every receiver, each with its own small jitter buffer,
// volume and place between left and right, and hides lost pieces of sound.

import type { Report, Samples, ToMixer } from './types/mixer.js';

// Every place in an array below is inside of it: `t` stays under TAPS, and in a ring it is what is left after its size.
const TAPS = 16, PHASES = 512;
// Windowed-sinc table, so 12 kHz sound becomes 48 kHz without whistling mirror images.
const TABLE = new Float32Array((PHASES + 1) * TAPS);
for (let p = 0; p <= PHASES; p++) {
  let sum = 0;
  for (let t = 0; t < TAPS; t++) {
    const x = t - TAPS / 2 + 1 - p / PHASES, window = .5 + .5 * Math.cos(Math.PI * x / (TAPS / 2));
    const value = Math.abs(x) >= TAPS / 2 ? 0 : (Math.abs(x) < 1e-9 ? 1 : Math.sin(Math.PI * x) / (Math.PI * x)) * window;
    TABLE[p * TAPS + t] = value;
    sum += value;
  }
  for (let t = 0; t < TAPS; t++) TABLE[p * TAPS + t]! /= sum;
}

const SHORTEST = .12, LONGEST = .5; // seconds of sound held ready
const TOO_MUCH = .3, WATCH = .5;     // seconds more than that, all the while in which it is watched
const HOLD = 4;                     // seconds of room in the buffer
const FADE = .005, JOIN = .003;
const SHORT_LAG = .005, LONG_LAG = .02, HIDE_FADE = .08; // seconds

/** Samples with those that were lost before them, whether they are unrelated to those, and the second channel. */
type Late = [samples: Samples, lost: number, jump: boolean, side: Samples | null];

class Voice {
  declare rate: number; declare buffer: Samples; declare side: Samples | null; declare sideEnd: number; declare tracks: Samples[];
  declare real: number; declare written: number; declare position: number; declare known: number; declare lag: number; declare late: Late[];
  declare target: number; declare playing: boolean; declare steady: number; declare least: number; declare watched: number; declare dropouts: number;
  declare left: number; declare right: number; declare wide: number; declare wantLeft: number; declare wantRight: number; declare wantWide: number; declare gain: number;
  constructor(rate: number) {
    this.rate = rate;
    this.buffer = new Float32Array(rate * HOLD);
    /** Half of left less right, of which `buffer` is the middle then. It is made when some of it first comes, and is silence after `sideEnd`. */
    this.side = null;
    this.sideEnd = 0;
    this.tracks = [this.buffer];
    /** What was received ends at `real`; from there to `written` it goes on made up. */
    this.real = 0;
    this.written = 0;
    this.position = 0;
    /** Where the made up part began, and how long the moment is that it repeats. */
    this.known = 0;
    this.lag = 0;
    /** Pieces that came too late, until there are enough of them to go on. */
    this.late = [];
    this.target = SHORTEST;
    this.playing = false;
    this.steady = 0;
    /** The least that waited lately, and for how many samples that was watched. */
    this.least = Infinity;
    this.watched = 0;
    this.dropouts = 0;
    this.left = this.right = this.wantLeft = this.wantRight = 0;
    this.wide = this.wantWide = 1;
    this.gain = 0;
  }

  /** Seconds of received sound that are waiting to be played. */
  get waiting(): number { return Math.max(0, this.real - this.position) / this.rate; }

  /** The first sample that can still be changed without being heard as a click. */
  get free(): number { return Math.ceil(this.position) + TAPS / 2 + 1; }

  /** The sample between `first` and `last` from which the sound goes on most like from `at`, so that going over makes no click. */
  mostLike(at: number, first: number, last: number): number {
    const { buffer } = this, size = buffer.length, match = Math.round(this.rate * JOIN);
    let best = last, most = -Infinity;
    for (let from = last; from >= first; from--) {
      let alike = 0, power = 1e-9;
      for (let i = 0; i < match; i++) { const v = buffer[(from + i) % size]!; alike += v * buffer[(at + i) % size]!; power += v * v; }
      alike /= Math.sqrt(power);
      if (alike > most) { most = alike; best = from; }
    }
    return best;
  }

  /** How far back the sound was most like its end. */
  likeness(): number {
    const longest = Math.round(this.rate * LONG_LAG), end = this.real - Math.round(this.rate * JOIN);
    return end < longest ? 0 : end - this.mostLike(end, end - longest, end - Math.round(this.rate * SHORT_LAG));
  }

  /** Make up sound until `end`: the last moment over and over, fading. */
  hide(end: number): void {
    const size = this.buffer.length;
    if (this.written === this.real) { this.lag = this.likeness(); this.known = this.real; }
    if (this.sideEnd > this.known - this.lag) this.sideEnd = Math.max(this.sideEnd, end);
    for (; this.written < end; this.written++) {
      const i = this.written - this.known, loud = this.lag ? 1 - i / (this.rate * HIDE_FADE) : 0;
      for (const track of this.tracks) track[this.written % size] = loud > 0 ? track[(this.known - this.lag + i % this.lag) % size]! * loud : 0;
    }
  }

  get ranDry(): boolean { return this.playing && this.written > this.real; }

  /** Add decoded samples. `lost` samples went missing just before them; `jump` means unrelated sound follows. `side` may be missing. */
  push(samples: Samples, lost: number, jump: boolean, side: Samples | null): void {
    if (this.late.length) return void this.late.push([samples, lost, jump, side]);
    // After a loss there is nothing wrong with the wait; without one, more has to be held ready from now on.
    if (this.ranDry && !lost) {
      if (!jump) { this.dropouts++; this.steady = 0; this.target = Math.min(LONGEST, this.target * 1.3); }
      return void this.late.push([samples, lost, jump, side]);
    }
    this.place(this.real + lost, samples, lost || jump, side);
  }

  /** Go on with what came too late, once there is enough of it. */
  resume(): void {
    if (this.late.reduce((n, [samples, lost]) => n + samples.length + lost, 0) < this.rate * this.target) return;
    const pieces = this.late;
    this.late = [];
    pieces.forEach(([samples, lost, jump, side], i) => this.place((i ? this.real : this.free) + lost, samples, !i || lost || jump, side));
  }

  /** Put samples where they belong, joined to made up sound before them if `blend`. */
  place(at: number, samples: Samples, blend: boolean | number, side: Samples | null): void {
    const { ranDry } = this, size = this.buffer.length, join = Math.round(this.rate * JOIN);
    // After a loss the sound takes its old place in time, even if some of it is over by now.
    const from = Math.max(at, ranDry ? this.free : at), end = at + samples.length;
    if (blend) this.hide(from + join);
    if (end > from + join || !blend) {
      if (side) {
        if (!this.side) this.tracks.push(this.side = new Float32Array(size));
        this.sideEnd = end;
      }
      this.tracks.forEach((track, n) => {
        const sound = n ? side : samples;
        for (let k = from; k < end; k++) {
          const s = sound ? sound[k - at]! : 0, part = blend ? Math.min(1, (k - from) / join) : 1;
          track[k % size] = part < 1 ? s * part + track[k % size]! * (1 - part) : s;
        }
      });
      this.written = end;
    }
    this.real = end;
    if (this.written < end) this.written = end;
    // Too far behind, for example after the tab was asleep: jump ahead.
    if (this.waiting > this.target + 1) this.skip(this.waiting - this.target);
  }

  /** Leave out about the next `seconds`, going over smoothly into what comes after them. */
  skip(seconds: number): void {
    const size = this.buffer.length, join = Math.round(this.rate * JOIN), old = Math.floor(this.position), to = old + Math.round(this.rate * seconds);
    const count = this.mostLike(old, to - Math.round(this.rate * LONG_LAG), to) - old;
    if (this.playing) {
      // Reading at a place takes in some samples before it as well.
      for (let i = 1 - TAPS / 2; i < join + TAPS; i++) {
        const part = Math.min(1, Math.max(0, i - TAPS / 2) / join), k = (old + count + i) % size;
        for (const track of this.tracks) track[k] = track[k]! * part + track[(old + i) % size]! * (1 - part);
      }
    }
    this.position += count;
    this.least = Infinity;
    this.watched = 0;
  }

  /** Sound that comes in lots leaves much waiting for a moment. Only what is never needed is too much. */
  watch(samples: number): void {
    this.least = Math.min(this.least, this.waiting);
    if ((this.watched += samples) < WATCH * sampleRate) return;
    if (this.least > this.target + TOO_MUCH) this.skip(this.least - this.target);
    this.least = Infinity;
    this.watched = 0;
  }

  read(this: { buffer: Samples }, p: number, buffer = this.buffer): number {
    const i = Math.floor(p), row = Math.round((p - i) * PHASES) * TAPS, size = buffer.length;
    let sum = 0;
    for (let t = 0, k = i - TAPS / 2 + 1; t < TAPS; t++, k++) if (k >= 0) sum += buffer[k % size]! * TABLE[row + t]!;
    return sum;
  }

  mix(L: Float32Array, R: Float32Array): void {
    if (this.late.length) this.resume();
    if (this.playing) this.watch(L.length);
    const { waiting } = this;
    if (!this.playing && waiting >= this.target) this.playing = true;
    // Drift between the radio's clock and this computer's is taken up by playing up to half a percent faster or slower.
    const pace = this.written > this.real ? 0 : Math.max(-.005, Math.min(.005, (waiting - this.target) * .02));
    const step = this.rate / sampleRate * (1 + pace), up = 1 / (FADE * sampleRate);
    for (let n = 0; n < L.length; n++) {
      let out = 0, side = 0;
      if (this.playing) {
        // Nothing left: whether it is late or lost shows when the next piece comes.
        if (this.free > this.written) this.hide(this.free + Math.round(this.rate * JOIN));
        this.gain = Math.min(1, this.gain + up);
        out = this.read(this.position) * this.gain;
        if (this.side && this.position < this.sideEnd + TAPS) side = this.read(this.position, this.side) * this.gain * this.wide;
        this.position += step;
      }
      this.left += (this.wantLeft - this.left) * .002;
      this.right += (this.wantRight - this.right) * .002;
      this.wide += (this.wantWide - this.wide) * .002;
      L[n]! += (out + side) * this.left;
      R[n]! += (out - side) * this.right;
    }
    if (this.playing && ++this.steady > 20 * sampleRate / L.length) { this.steady = 0; this.target = Math.max(SHORTEST, this.target * .9); }
  }
}

/** A grabbed piece, played round and round. */
class Loop {
  declare rate: number; declare buffer: Samples; declare position: number;
  declare left: number; declare right: number; declare wantLeft: number; declare wantRight: number; declare wantWide?: number; // it is told, and has one channel
  constructor(rate: number, samples: Samples) {
    const join = Math.min(samples.length >> 1, Math.round(rate * .005));
    for (let i = 0; i < join; i++) { samples[i]! *= i / join; samples[samples.length - 1 - i]! *= i / join; }
    this.buffer = samples;
    this.rate = rate;
    this.position = 0;
    this.left = this.right = this.wantLeft = this.wantRight = 0;
  }
  mix(L: Float32Array, R: Float32Array): void {
    const { buffer } = this, step = this.rate / sampleRate;
    for (let n = 0; n < L.length; n++) {
      const s = Voice.prototype.read.call(this, this.position);
      this.position = (this.position + step) % buffer.length;
      this.left += (this.wantLeft - this.left) * .002;
      this.right += (this.wantRight - this.right) * .002;
      L[n]! += s * this.left;
      R[n]! += s * this.right;
    }
  }
}

registerProcessor('mixer', class extends AudioWorkletProcessor {
  declare voices: Map<number, Voice | Loop>; declare blocks: number;
  constructor() {
    super();
    this.voices = new Map();
    this.blocks = 0;
    this.port.onmessage = ({ data }) => {
      const m = data as ToMixer /* only audio.ts has the other end */, v = this.voices.get(m.id);
      if (m.type === 'open') this.voices.set(m.id, new Voice(m.rate));
      else if (m.type === 'loop') this.voices.set(m.id, Object.assign(new Loop(m.rate, m.samples), v && { wantLeft: v.wantLeft, wantRight: v.wantRight }));
      else if (m.type === 'close') this.voices.delete(m.id);
      else if (v && m.type === 'samples' && v instanceof Voice) v.push(m.samples, m.lost, m.jump, m.side);
      else if (v && m.type === 'level') { v.wantLeft = m.left; v.wantRight = m.right; v.wantWide = m.wide ?? 1; }
    };
  }
  override process(_: Float32Array[][], [out]: Float32Array[][]): boolean {
    const L = out![0]!, /* audio.ts makes it with one output */ R = out![1] ?? new Float32Array(L.length);
    for (const v of this.voices.values()) v.mix(L, R);
    if (++this.blocks % 24 === 0) {
      this.port.postMessage([...this.voices].map(([id, v]): Report => v instanceof Loop
        ? { id, part: v.position / v.buffer.length }
        : { id, waiting: v.waiting, dropouts: v.dropouts }));
    }
    return true;
  }
});
