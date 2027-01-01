// What audio.ts and mixer-worklet.ts say to each other. They have different globals, so this has neither side's.
/** Sound: from -1 to 1. */
export type Samples = Float32Array<ArrayBuffer>;

/** To the mixer, about the receiver `id`. */
export type ToMixer =
  | { type: 'open', id: number, rate: number }
  | { type: 'close', id: number }
  /** `lost` samples went missing just before these; `jump` means unrelated sound follows. `side` is half of left less right. */
  | { type: 'samples', id: number, samples: Samples, side: Samples | null, lost: number, jump: boolean }
  /** How loud it is on each side, and how much of its stereo is left, from 0 to 1. */
  | { type: 'level', id: number, left: number, right: number, wide: number }
  | { type: 'loop', id: number, rate: number, samples: Samples };
/** From the mixer, a few times a second: seconds of sound that wait and how often there was none, or how far a loop is, from 0 to 1. */
export type Report = { id: number, waiting?: number, dropouts?: number, part?: number };
