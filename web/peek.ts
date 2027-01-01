// Peek: hold P over the waterfall to hear a signal without opening anything.
import { isOn } from './audio.js';
import { mixAll, startListening, stopListening } from './link.js';
import { MODES, modeFor, reads } from './modes.js';
import { add } from './receivers.js';
import { firstClarity } from './receiver-window.js';
import { under } from './signals.js';
import { save } from './state.js';
import { at, tipTop, width } from './view.js';
import { hideTip, showTip } from './scope.js';
import { mhz, toast, typing } from './util.js';
import type { Listener } from './link.js';
import type { Signal } from './signals.js';

let peek: Listener | null = null, pointer: { s: Signal | null, f: Khz } | null = null;
export const peeking = (): boolean => !!peek;

/** The signal that is pointed at and where, or null when the pointer leaves the waterfall. */
export function pointAt(s: Signal | null, f: Khz | undefined = s?.f): void {
  pointer = f == null ? null : { s, f };
  // Its measured frequency may have changed a little meanwhile.
  if (peek && !(s && Math.abs(s.f - peek.f) <= peek.bw * .3)) stop(false);
}

function stop(open: boolean): void {
  if (!peek) return;
  const { mode, f } = peek;
  stopListening(peek);
  peek = null;
  hideTip();
  mixAll();
  if (open) { add({ mode, f, mute: false }); save(); }
}

export function setupPeek(): void {
  document.addEventListener('keydown', (e) => {
    if (typing(e.target) || e.ctrlKey || e.metaKey || e.altKey) return;
    if (peek && e.key === 'Enter') { e.preventDefault(); return stop(true); }
    if (e.key.toLowerCase() !== 'p' || e.repeat || peek || !pointer) return;
    const s = pointer.s ?? under(pointer.f), mode = s && modeFor(s); // somebody may have begun under it since
    if (!mode) return;
    if (!isOn()) return toast('Press Listen first, then hold P.');
    peek = { inFront: true, mode, f: s.f, bw: MODES[mode].bw, vol: 75, pan: 0, reads: reads(mode), fx: firstClarity(mode), onStopped: () => stop(false) };
    startListening(peek);
    showTip(at(s.f) / 100 * width(), tipTop(), `Listening to ${mhz(s.f)} ${mode}. Release P to leave, Enter to open it`);
  });
  document.addEventListener('keyup', (e) => { if (e.key.toLowerCase() === 'p') stop(false); });
  addEventListener('blur', () => stop(false));
}
