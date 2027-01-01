// The strip along the bottom: when people were talking, and where you are in it.
import { clockTime, isLive, isPaused, live, pause, playhead, reach, secondsAgo, seek, span, timeOf, rateOf } from './clock.js';
import { $, FONT, ICON, ago, clamp, small } from './util.js';
import type { ServerOf } from './connection.js';

const BAR = 4; // pixels
const NUMBERS = 11; // pixels kept for the time below the bars
const STEPS = [1, 2, 5, 10, 15, 30, 60, 120, 180, 360].map((minutes) => minutes * 60_000), APART = 130;
/** A strip with less between its quietest and busiest moments than this stays low, instead of making much of little. */
const LEAST = 40;
/** How much was said in a step of so many milliseconds that begins at `ms`, from 0 to 255. */
type Step = { ms: SignalMs, step: number, level: number };
let activity: Step[] = [], marks: SignalMs[] = [];

/** Voice activity: one level per step, oldest first. A newer message replaces what it covers. */
export function onActivity(m: ServerOf<'activity'>): void {
  const from = timeOf(m.from), rate = rateOf(m.from.epoch);
  if (from == null || !m.step_samples) return;
  const step = m.step_samples * 1000 / rate, to = from + step * m.levels.length;
  activity = [...activity.filter((a) => a.ms < from || a.ms >= to), ...m.levels.map((level, i) => ({ ms: from + i * step, step, level }))]
    .sort((a, b) => a.ms - b.ms).slice(-2000);
  drawTimeline();
}
export function forgetActivity(): void { activity = []; marks = []; }
/** Moments to point out. */
export function setMarks(list: SignalMs[]): void { marks = list; drawTimeline(); }

/** Activity at a moment, 0 to 1, smoothed between steps. */
function level(ms: SignalMs): number {
  const i = activity.findLastIndex((a) => a.ms + a.step / 2 <= ms), a = activity[i], b = activity[i + 1];
  if (!a) return (b && ms >= b.ms ? b.level : 0) / 255;
  if (ms > a.ms + a.step * 2.5) return 0;
  const u = b ? clamp((ms - a.ms - a.step / 2) / (b.ms - a.ms), 0, 1) : 0;
  return (a.level + ((b?.level ?? a.level) - a.level) * u) / 255;
}

/** The quietest and busiest moments shown, so that the bars use the room they have. */
function extremes(from: SignalMs): [low: number, range: number] {
  let low = 255, high = 0;
  for (const a of activity) if (a.ms + a.step > from) { low = Math.min(low, a.level); high = Math.max(high, a.level); }
  low = Math.min(low, high);
  return [low / 255, Math.max(LEAST, high - low) / 255];
}

/** Times on the clock, at whole minutes and a comfortable distance. */
function drawNumbers(c: CanvasRenderingContext2D, now: SignalMs, all: number, W: number, H: number, x: (ms: SignalMs) => number) {
  const apart = Math.min(APART, W / 3), step = STEPS.find((s) => s / all * W >= apart) ?? STEPS.at(-1)!, zone = new Date(now).getTimezoneOffset() * 60_000;
  c.font = `10px ${FONT}`;
  c.textAlign = 'center';
  c.fillStyle = '#c9dad48c';
  for (let ms = Math.ceil((now - all - zone) / step) * step + zone; ms < now; ms += step) {
    const at = x(ms);
    if (at > 18 && at < W - 18) c.fillText(clockTime(ms), at, H - 1.5);
  }
}

function drawTimeline() {
  const canvas = $('tl'), W = canvas.clientWidth, H = canvas.clientHeight, dense = Math.min(2, devicePixelRatio || 1);
  if (W < 20) return;
  if (canvas.width !== W * dense || canvas.height !== H * dense) { canvas.width = W * dense; canvas.height = H * dense; }
  const thin = H < 24, c = canvas.getContext('2d')!, all = span() * 1000, now = live(), count = Math.floor(W / BAR), step = all / count;
  const x = (ms: SignalMs) => (ms - now + all) / all * W, head = x(playhead()), kept = x(now - reach() * 1000);
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.clearRect(0, 0, W, H);
  const [low, range] = extremes(now - all), room = thin ? H : H - NUMBERS;
  if (!thin) drawNumbers(c, now, all, W, H, x);
  for (let i = Math.ceil((now - all) / step); i * step < now; i++) {
    const left = x(i * step), h = (thin ? 2 : 3) + clamp((level(i * step) - low) / range, 0, 1) * (room - (thin ? 2 : 5));
    c.fillStyle = left < kept - BAR ? '#7fb8b022' : left <= head ? '#7fb8b0' : '#7fb8b04d';
    c.beginPath();
    c.roundRect(left, (room - h) / 2, 2.4, h, 1.2);
    c.fill();
  }
  c.fillStyle = getComputedStyle(document.documentElement).getPropertyValue('--mark') || '#f2c14e';
  for (const m of marks) if (x(m) > 0) { c.beginPath(); c.arc(x(m) + 1, 4, 3, 0, 7); c.fill(); }
  c.fillRect(clamp(head - 1, 0, W - 2), 0, 2, room);
}

let shownPause: boolean | null = null;
// ---------- on a phone: a thin line, until somebody wants more of it ----------
const STAYS = 5000; // milliseconds after the last touch
let openUntil: ClockMs = 0;
/** Away from live, or without a connection, it says so and offers the way back. */
const isNeeded = () => !isLive() || isPaused() || ['waiting', 'silent', 'cut'].includes(document.documentElement.dataset.line ?? '');
const isThin = () => small.matches && !document.documentElement.classList.contains('timed');
function stretch() {
  const on = small.matches && (isNeeded() || performance.now() < openUntil || $('time').contains(document.activeElement) && !!$('time').querySelector(':focus-visible'));
  document.documentElement.classList.toggle('timed', on);
}
function open() { openUntil = performance.now() + STAYS; stretch(); }

export function drawTime(): void {
  const s = Math.round(secondsAgo()), words = isLive() ? '' : s < 60 ? `${s} s ago` : `${Math.floor(s / 60)} min ${s % 60} s ago`;
  document.documentElement.classList.toggle('past', !isLive());
  if (shownPause !== isPaused()) {
    shownPause = isPaused();
    $('pz').innerHTML = shownPause ? ICON.play : ICON.pause;
    $('pz').setAttribute('aria-label', shownPause ? 'Play' : 'Pause');
  }
  $('when').textContent = words;
  stretch();
  $('live').setAttribute('aria-pressed', isLive());
  const slider = $('tl');
  slider.setAttribute('aria-label', `The last ${Math.round(span() / 60)} minutes`);
  slider.setAttribute('aria-valuemax', span());
  slider.setAttribute('aria-valuenow', span() - s);
  slider.setAttribute('aria-valuetext', words || 'Live');
  drawTimeline();
}

export function setupTimeline(): void {
  const canvas = $('tl'), tip = $('tltip');
  let down = false;
  // The first touch only opens it, as everything moves then.
  $('time').addEventListener('pointerdown', (e) => { const was = isThin(); open(); if (was) { e.preventDefault(); e.stopPropagation(); } }, true);
  $('time').addEventListener('pointermove', () => { if (down) open(); }, true);
  $('time').addEventListener('focusin', stretch);
  // "2 min ago" takes room beside it. While it is held it keeps its width, or it would slip away under the finger.
  const hold = (on: boolean) => { canvas.style.flex = on ? `0 0 ${canvas.getBoundingClientRect().width}px` : ''; };
  const part = (e: PointerEvent) => { const b = canvas.getBoundingClientRect(); return clamp((e.clientX - b.left) / b.width, 0, 1); };
  const go = (e: PointerEvent) => { const u = part(e); seek(u > .992 ? 0 : (1 - u) * span()); drawTime(); };
  canvas.addEventListener('pointerdown', (e) => { if (e.button) return; canvas.setPointerCapture(e.pointerId); down = true; hold(true); go(e); });
  for (const k of ['pointerup', 'pointercancel', 'lostpointercapture']) canvas.addEventListener(k, () => { down = false; hold(false); });
  canvas.addEventListener('pointerleave', () => { tip.style.display = 'none'; });
  canvas.addEventListener('pointermove', (e) => {
    if (down) go(e);
    const seconds = (1 - part(e)) * span();
    tip.textContent = seconds > reach() ? 'Not recorded yet' : seconds < 1 ? 'Live' : `${clockTime(live() - seconds * 1000)}, ${ago(seconds)}`;
    tip.style.display = 'block';
    tip.style.left = clamp(e.clientX - tip.offsetWidth / 2, 8, innerWidth - tip.offsetWidth - 8) + 'px';
  });
  canvas.addEventListener('keydown', (e) => {
    const ways: Record<string, number> = { ArrowLeft: 10, ArrowRight: -10, PageUp: 60, PageDown: -60, Home: span(), End: -span() }, d = ways[e.key];
    if (d) { e.preventDefault(); seek(secondsAgo() + d); drawTime(); }
  });
  new ResizeObserver(drawTimeline).observe(canvas);
  $('live').onclick = () => { seek(0); drawTime(); };
  $('pz').onclick = () => { pause(!isPaused()); drawTime(); };
}
