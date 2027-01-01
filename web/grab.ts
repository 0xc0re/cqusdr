// Grab: box a piece of the waterfall to loop it, name it, decode it or open a receiver on it.
import { isOn, loop, record, reports } from './audio.js';
import { live, playhead, seek } from './clock.js';
import { partAt } from './dial.js';
import { slotOf, ROW_MS } from './history.js';
import { again, release, startListening, stopListening } from './link.js';
import { MODES, modeFor, reads } from './modes.js';
import { add } from './receivers.js';
import { firstClarity } from './receiver-window.js';
import { hideTip } from './scope.js';
import { signalsAt } from './signals.js';
import { canShare, share, shareName } from './share.js';
import { save } from './state.js';
import { agoAt, mark } from './relief.js';
import { TOP, freqAt, glide, land, view } from './view.js';
import { drawPiece } from './waterfall.js';
import { openSide, shutSide, side, sides } from './windows.js';
import { $, clamp, coarse, el, hideToast, mhz, text, toast } from './util.js';
import type { Listener } from './link.js';
import type { ModeName } from './modes.js';
import type { Signal } from './signals.js';
import type { SideWindow } from './windows.js';

/** A piece of the band in a window of its own: from `lo` to `hi`, and from one moment to the other. */
interface Clip extends SideWindow {
  lo: Khz, hi: Khz, from: SignalMs, to: SignalMs,
  /** Its picture, from when it has been drawn. */
  picture: ImageData | null,
  /** Makes what hears it, where there was a signal, and what hears it now. */
  make?: () => Listener, listener: Listener | null, playing: boolean,
  /** The button that plays it, and ends that. */
  loop?: HTMLButtonElement,
}
/** A place on the band and in time. */
type Spot = { f: Khz, ms: SignalMs };

const MOST = 4, PIXEL_MS = 50, FARTHEST = 40_000; // milliseconds back that can be told apart on the land
let grabbing = false;
const clips: Clip[] = [];
export const isGrabbing = (): boolean => grabbing;
export function setGrab(on: boolean): void {
  grabbing = on;
  document.documentElement.classList.toggle('grab', on);
  $('grab').setAttribute('aria-pressed', on);
  if (on) toast(`Draw a box around any signal on the waterfall.${coarse.matches ? '' : ' Shift and drag works any time.'}`);
}

const edges = (a: Spot, b: Spot): [lo: Khz, hi: Khz, from: SignalMs, to: SignalMs] => [Math.min(a.f, b.f), Math.max(a.f, b.f), Math.min(a.ms, b.ms), Math.max(a.ms, b.ms)];
/** Start drawing a box from a press on the waterfall. */
export function lasso(k: PointerEvent): void {
  const scope = $('scope'), box = scope.getBoundingClientRect(), frame = $('lasso'), now = playhead();
  const x0 = k.clientX - box.left, y0 = clamp(k.clientY - box.top, TOP, box.height);
  let x = x0, y = y0;
  scope.setPointerCapture(k.pointerId);
  hideTip();
  // On the land it is a piece of the ground, however that looks from here.
  const ground = (m: PointerEvent): Spot => ({ f: freqAt(clamp(m.clientX, box.left, box.right), m.clientY), ms: now - clamp(agoAt(clamp(m.clientY, box.top, box.bottom)), 0, FARTHEST) }), one = land.on ? ground(k) : null;
  let other = one;
  const move = (m: PointerEvent) => {
    x = clamp(m.clientX - box.left, 0, box.width);
    y = clamp(m.clientY - box.top, TOP, box.height);
    if (one) { other = ground(m); mark(...edges(one, other)); return; }
    Object.assign(frame.style, { display: 'block', left: Math.min(x, x0) + 'px', top: Math.min(y, y0) + 'px', width: Math.abs(x - x0) + 'px', height: Math.abs(y - y0) + 'px' });
  };
  const events = new AbortController(), { signal } = events;
  const end = () => { events.abort(); frame.style.display = 'none'; mark(null); setGrab(false); hideToast(); };
  scope.addEventListener('pointermove', move, { signal });
  scope.addEventListener('pointercancel', end, { signal });
  scope.addEventListener('pointerup', () => {
    end();
    if (Math.abs(x - x0) < 8 || Math.abs(y - y0) < 12) return;
    if (one && other) return openClip(...edges(one, other));
    const f = (px: number): Khz => view.lo + px / box.width * view.w, ms = (py: number): SignalMs => now - (py - TOP) * PIXEL_MS;
    openClip(f(Math.min(x, x0)), f(Math.max(x, x0)), ms(Math.max(y, y0)), ms(Math.min(y, y0)));
  }, { signal });
}

// What each kind of signal is easily mistaken for.
const MISTAKEN: Record<string, string> = { voice: 'a data burst', Morse: 'a steady carrier', 'PSK31 text': 'slow Morse', 'FT8 data': 'another slow data mode', 'RTTY teletype': 'two separate carriers', 'AM broadcast or voice': 'two stations at once', 'FM voice': 'digital voice' };

function guess(s: Signal | undefined, mode: ModeName | null | undefined, lo: Khz, seconds: number): string {
  if (!s || !mode) return `Nothing recognized in these ${seconds} seconds.`;
  const { kind } = MODES[mode], part = partAt(lo), reasons = [...s.why, ...(part ? [`in the band's ${part} section`] : [])].join(', ');
  const what = kind === 'voice' ? `voice (${mode})` : kind, other = MISTAKEN[kind];
  return `Most likely ${what}${reasons ? `: ${reasons}` : ''}.${other ? ` Could be ${other}.` : ''} ${seconds} s long.`;
}

function openClip(lo: Khz, hi: Khz, from: SignalMs, to: SignalMs): void {
  if (clips.length >= MOST) return toast('Four clips are open. Close one to grab another.');
  const overlap = (s: Signal) => Math.min(hi, s.hi) - Math.max(lo, s.lo);
  const s = signalsAt((from + to) / 2).filter((q) => overlap(q) > 0).sort((a, b) => b.snr - a.snr)[0], mode = s && modeFor(s);
  const c: Clip = Object.assign(side('clip', `Clip ${mhz(s?.f ?? (lo + hi) / 2)}`, 120, 330, 270, () => close(c)), { lo, hi, from, to, playing: false, picture: null, listener: null });
  c.el.removeAttribute('id');
  c.el.classList.add('clip');
  c.body.append(el('canvas'), text('p', guess(s, mode, lo, Math.max(1, Math.round((to - from) / 1000)))), el('div', 'said'), el('div', 'bt'));
  const canvas = c.body.querySelector('canvas')!; // it was put there just now, as what is asked for below
  canvas.setAttribute('role', 'img');
  canvas.setAttribute('aria-label', 'The piece you grabbed');
  const button = (label: string, go: (b: HTMLButtonElement) => unknown) => { const b = text('button', label); b.onclick = () => go(b); c.body.querySelector('.bt')!.append(b); return b; };
  if (s && mode) {
    c.make = () => ({ inFront: true, mode, f: s.f, bw: MODES[mode].bw, vol: 80, pan: 0, fx: firstClarity(mode), reads: reads(mode) });
    c.loop = button('Loop', () => c.playing ? stop(c) : play(c));
    if (reads(mode)) button('Decode', () => play(c, true));
    button('Open receiver', () => { add({ mode, f: s.f, mute: false }); save(); });
  }
  button('Go to this moment', () => { seek((live() - to) / 1000); glide(lo - (hi - lo) * 2, (hi - lo) * 5); });
  if (s && mode && canShare()) button(shareName(), () => share({ f: s.f, mode }, from));
  clips.push(c);
  openSide(c, (lo + hi) / 2);
  canvas.width = Math.max(60, canvas.clientWidth);
  canvas.height = Math.max(30, canvas.clientHeight);
  const rows = (to - from) / ROW_MS;
  c.picture = drawPiece(canvas, (y) => slotOf(to) - Math.floor(y / canvas.height * rows), canvas.height, lo, hi - lo);
}

/** Give the piece a receiver of its own, replay that stretch once, and keep the sound to go round. */
function play(c: Clip, forText?: boolean): void {
  if (!c.make) return;
  if (!forText && !isOn()) return toast('Press Listen first.');
  stop(c);
  const listener = c.listener = c.make(), said = c.body.querySelector('.said')!;
  if (listener.reads) said.textContent = '';
  listener.onDecoded = ({ at_ms, payload: p }) => {
    if (p.type !== 'message' && p.type !== 'stream' || at_ms < c.from - 1000 || at_ms > c.to + 1000 || !p.text) return;
    said.textContent += p.type === 'message' ? p.text + '\n' : p.text;
  };
  listener.onStopped = listener.onTrouble = () => stop(c);
  listener.onOpened = () => {
    record(listener.rid, c.from, c.to, (samples, rate) => {
      if (!samples) { stop(c); return toast('That moment is too long ago to play.'); }
      // The sound is all here now, so the server's receiver is free again. Text can trail behind it.
      if (isOn() && listener.rid != null) loop(listener.rid, samples, rate);
      setTimeout(() => { if (c.listener === listener) isOn() ? release(listener) : stop(c); }, listener.reads ? 3000 : 0);
    });
    again(listener, (playhead() - c.from) / 1000);
  };
  startListening(listener);
  c.playing = true;
  if (c.loop) c.loop.textContent = 'Stop';
}
function stop(c: Clip): void {
  if (c.listener) stopListening(c.listener);
  c.listener = null;
  c.playing = false;
  if (c.loop) c.loop.textContent = 'Loop';
  drawLine(c, null);
}
function close(c: Clip): void {
  stop(c);
  shutSide(c);
  clips.splice(clips.indexOf(c), 1);
  sides.splice(sides.indexOf(c), 1);
}
export function closeClips(): void { for (const c of [...clips]) close(c); }

/** A white line shows which moment is being heard. */
function drawLine(c: Clip, part: number | null): void {
  const canvas = c.body.querySelector('canvas')!, x = canvas.getContext('2d')!;
  if (!c.picture) return;
  x.putImageData(c.picture, 0, 0);
  if (part == null) return;
  x.fillStyle = '#fff';
  x.fillRect(0, (1 - part) * canvas.height, canvas.width, 2);
}
export function tickClips(): void { for (const c of clips) { const part = c.listener && reports.get(c.listener.rid)?.part; if (part != null) drawLine(c, part); } }
