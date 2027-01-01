// Fingers on the band: two of them zoom and slide it like a sheet of glass, a double tap zooms in.
import { lean } from './relief.js';
import { glideBy, hold, land, shareAt, view } from './view.js';
import { $, handOver, hit } from './util.js';

const DOUBLE = 260;  // milliseconds within which a second tap belongs to the first
const NEAR = 40;     // pixels from it
const CLOSEST = 24;  // fingers nearer than this would zoom wildly
const LEAN = 14;     // pixels that both go up or down before that leans the land
export const PER_PIXEL = .14; // degrees that it leans by
/** A finger on the band: where it is, where it began, when and on what, and whether it has stayed there. */
type Finger = { x: number, y: number, x0: number, y0: number, at: number, on: Element, id: number, still: boolean };
/** The frequency under the finger or between two of them, and where that is. Of two also what they saw of the band, whether
 *  they are side by side, how far apart, how high each was, and what they do, once that is known. */
type Grip = { f: Khz, x: number, y: number, w: Khz, level: boolean, far: number, a: number, b: number, way: '' | 'zoom' | 'lean' };
const down = new Map<number, Finger>();
let grip: Grip | null = null; // what lay under the fingers when their number last changed
let several = false; // more than one since the first came down
let tapped: { x: number, y: number, at: number } | null = null; // the last tap, which another may make a double one
let waiting: { act: () => void, timer: number } | null = null; // what that tap is for

const share = shareAt, freqAt = (x: number, y: number): Khz => view.lo + share(x, y) * view.w;
const spread = (a: Finger, b: Finger, level: boolean) => Math.max(CLOSEST, level ? Math.abs(a.x - b.x) : Math.hypot(a.x - b.x, a.y - b.y));

function take(): void {
  const [a, b] = [...down.values()];
  if (!a) return;
  if (!b) { grip = { f: freqAt(a.x, a.y), x: a.x, y: a.y, w: view.w, level: false, far: 1, a: a.y, b: a.y, way: 'zoom' }; return; }
  // Side by side, each finger keeps the frequency it is on. One above the other, only the middle can.
  const level = Math.abs(a.x - b.x) > Math.abs(a.y - b.y);
  const x = (a.x + b.x) / 2, y = (a.y + b.y) / 2;
  grip = { f: freqAt(x, y), x, y, w: view.w, level, far: spread(a, b, level), a: a.y, b: b.y, way: land.on ? '' : 'zoom' };
}
function follow(): void {
  const [a, b] = [...down.values()];
  if (!a || !grip) return;
  if (b && !grip.way) {
    // Two that go up or down together lean the land. Whichever they do first counts until one is lifted.
    const up = a.y - grip.a, down = b.y - grip.b;
    if (up * down > 0 && Math.min(Math.abs(up), Math.abs(down)) > LEAN) Object.assign(grip, { way: 'lean', y: (a.y + b.y) / 2 } satisfies Partial<typeof grip>);
    else if (Math.abs(spread(a, b, grip.level) - grip.far) > LEAN || Math.abs((a.x + b.x) / 2 - grip.x) > LEAN) { take(); grip.way = 'zoom'; }
    return;
  }
  if (b && grip.way === 'lean') { const y = (a.y + b.y) / 2; lean((y - grip.y) * PER_PIXEL); grip.y = y; return; }
  if (b) hold(grip.f, share((a.x + b.x) / 2, grip.y), grip.w * grip.far / spread(a, b, grip.level)); else hold(grip.f, share(a.x, grip.y), view.w);
}

/** What a tap is for is done once it can't become a double tap any more. */
export function afterTap(act: () => void): void {
  waiting = { act, timer: setTimeout(doTap, DOUBLE) };
}
export const isWaiting = (): boolean => !!waiting;
function doTap(): void { const w = waiting; waiting = null; clearTimeout(w?.timer); w?.act(); }
function forgetTap(): void { clearTimeout(waiting?.timer); waiting = null; }

/** Has to be set up before anything else listens to the band. `begin` is called when a second finger lands. */
export function setupFingers(begin: () => void): void {
  const scope = $('scope'), listen = (kind: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel', act: (k: PointerEvent) => void) => scope.addEventListener(kind, (k) => { if (k.pointerType === 'touch' && k.isTrusted) act(k); }, true);
  const near = (k: PointerEvent) => tapped && k.timeStamp - tapped.at < DOUBLE + 60 && Math.hypot(k.clientX - tapped.x, k.clientY - tapped.y) < NEAR;
  listen('pointerdown', (k) => {
    if (k.isPrimary) { down.clear(); several = false; }
    down.set(k.pointerId, { x: k.clientX, y: k.clientY, x0: k.clientX, y0: k.clientY, at: k.timeStamp, on: hit(k) ?? scope, id: k.pointerId, still: true });
    if (waiting) near(k) ? forgetTap() : doTap();
    if (down.size < 2) return;
    k.stopImmediatePropagation();
    if (!several) {
      const first = down.values().next().value!; // there are two
      several = true;
      tapped = null;
      handOver(first.on, first.id);
      begin();
    }
    take();
  });
  listen('pointermove', (k) => {
    const finger = down.get(k.pointerId);
    if (!finger) return;
    finger.x = k.clientX; finger.y = k.clientY;
    if (Math.hypot(finger.x - finger.x0, finger.y - finger.y0) > 10) finger.still = false;
    if (!several) return;
    k.stopImmediatePropagation();
    follow();
  });
  listen('pointercancel', (k) => {
    down.delete(k.pointerId);
    if (several && down.size) take();
  });
  listen('pointerup', (k) => {
    const finger = down.get(k.pointerId);
    down.delete(k.pointerId);
    if (several) {
      k.stopImmediatePropagation();
      if (down.size) take(); // the one that stays goes on from here
      return;
    }
    if (!finger?.still || k.timeStamp - finger.at > 300 || finger.on.closest('button')) { tapped = null; return; }
    if (!near(k)) { tapped = { x: k.clientX, y: k.clientY, at: k.timeStamp }; return; }
    tapped = null;
    k.stopImmediatePropagation();
    handOver(finger.on, finger.id);
    begin();
    glideBy(.4, share(k.clientX, k.clientY)); // the spot stays where it is
  });
}
