// Binary frames and audio codecs, exactly as crates/proto/src/frame.rs defines them.
import type { At, FrameHeaderBytes, ProtocolVersion } from './protocol-types.js';
import type { Samples } from './types/mixer.js';

export const PROTOCOL_VERSION: ProtocolVersion = 11;
const HEADER: FrameHeaderBytes = 20;

/** A row of the waterfall or of a close-up: a level for each column between two frequencies, 0 where nothing was received. */
export type RowFrame = { kind: 'spectrum' | 'closeUp', stream: number, earlier: boolean, at: At, levels: Uint8Array<ArrayBuffer>, low: Hz, high: Hz };
export type TraceFrame = { kind: 'trace', stream: number, at: At, levels: Uint8Array<ArrayBuffer> };
/** `side` is half of left less right where there are two channels, and `samples` their middle. */
export type AudioFrame = { kind: 'audio', stream: number, at: At, samples: Samples, side: Samples | null };
export type Frame = RowFrame | TraceFrame | AudioFrame;

/** @returns null for anything malformed. */
export function readFrame(buffer: ArrayBuffer): Frame | null {
  if (buffer.byteLength < HEADER) return null;
  const v = new DataView(buffer), kind = v.getUint8(0), codec = v.getUint8(1), count = v.getUint16(2, true);
  const at: At = { epoch: v.getUint32(8, true), sample: Number(v.getBigUint64(12, true)) };
  if ((kind === 1 || kind === 3) && codec === 0) {
    if (!count || buffer.byteLength < HEADER + count + 16) return null;
    const low = v.getFloat64(HEADER + count, true), high = v.getFloat64(HEADER + count + 8, true);
    const stream = v.getUint32(4, true);
    return high > low ? { kind: kind === 1 ? 'spectrum' : 'closeUp', stream, earlier: kind === 1 && stream === 1, at, levels: new Uint8Array(buffer, HEADER, count), low, high } : null;
  }
  // One line of levels for each place that was asked for. `stream` is the serial of the question.
  if (kind === 4 && codec === 0) return count && buffer.byteLength >= HEADER + count ? { kind: 'trace', stream: v.getUint32(4, true), at, levels: new Uint8Array(buffer, HEADER, count) } : null;
  if (kind !== 2) return null;
  const samples = codec === 0 ? readPcm(v, count) : codec === 1 || codec === 2 ? readAdpcm(v, count) : null;
  // Of two channels `samples` is their middle, and `side` half of left less right.
  const side = codec === 2 ? readAdpcm(v, count, HEADER + 4 + Math.ceil(count / 2)) : null;
  return samples && (side || codec !== 2) ? { kind: 'audio', stream: v.getUint32(4, true), at, samples, side } : null;
}

function readPcm(v: DataView, count: number): Samples | null {
  if (v.byteLength < HEADER + count * 2) return null;
  const out = new Float32Array(count);
  for (let i = 0; i < count; i++) out[i] = v.getInt16(HEADER + i * 2, true) / 32768;
  return out;
}

// Of both every index that is used below is there: 0 to 7, and 0 to 88.
const INDEX = [-1, -1, -1, -1, 2, 4, 6, 8];
const STEPS = [
  7, 8, 9, 10, 11, 12, 13, 14, 16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130, 143, 157, 173,
  190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796, 876, 963, 1060, 1166, 1282, 1411, 1552, 1707, 1878, 2066,
  2272, 2499, 2749, 3024, 3327, 3660, 4026, 4428, 4871, 5358, 5894, 6484, 7132, 7845, 8630, 9493, 10442, 11487, 12635, 13899, 15289, 16818,
  18500, 20350, 22385, 24623, 27086, 29794, 32767,
];

function readAdpcm(v: DataView, count: number, from: number = HEADER): Samples | null {
  if (v.byteLength < from + 4 + Math.ceil(count / 2)) return null;
  let value = v.getInt16(from, true), index = Math.min(88, v.getUint8(from + 2));
  const out = new Float32Array(count);
  for (let i = 0; i < count; i++) {
    const pair = v.getUint8(from + 4 + (i >> 1)), code = i & 1 ? pair >> 4 : pair & 15, step = STEPS[index]!;
    let change = step >> 3;
    if (code & 4) change += step;
    if (code & 2) change += step >> 1;
    if (code & 1) change += step >> 2;
    value = Math.min(32767, Math.max(-32768, code & 8 ? value - change : value + change));
    index = Math.min(88, Math.max(0, index + INDEX[code & 7]!));
    out[i] = value / 32768;
  }
  return out;
}
