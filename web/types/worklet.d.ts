// What the audio thread has besides the language itself, as far as mixer-worklet uses it.
// https://webaudio.github.io/web-audio-api/#AudioWorkletGlobalScope

/** How many samples a second the sound card gets. */
declare const sampleRate: number;
declare const currentFrame: number;
declare const currentTime: number;

interface MessageEvent { readonly data: unknown }
interface MessagePort {
  onmessage: ((event: MessageEvent) => void) | null;
  postMessage(message: unknown, give?: ArrayBufferLike[]): void;
}

declare abstract class AudioWorkletProcessor {
  constructor(options?: unknown);
  readonly port: MessagePort;
  /** Inputs and outputs, each with its channels of 128 samples. The sound goes on while it says true. */
  abstract process(inputs: Float32Array[][], outputs: Float32Array[][], parameters: Record<string, Float32Array>): boolean;
}
declare function registerProcessor(name: string, processor: new (options?: unknown) => AudioWorkletProcessor): void;
