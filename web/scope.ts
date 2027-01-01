// Pointing at the waterfall, by hand or with the keyboard: the tip, the highlight and the aiming line.
import { inWords, lightMark, named, onScreen } from './labels.js';
import { MODES, modeFor, pass } from './modes.js';
import { under } from './signals.js';
import { at, center, inView, tipTop, view, width } from './view.js';
import { theBand } from './state.js';
import { $, clamp, say } from './util.js';
import type { Label } from './labels.js';
import type { Signal } from './signals.js';

export function showTip(x: number, y: number, words: string): void {
  const e = $('tip');
  e.textContent = words;
  e.style.display = 'block';
  e.style.left = clamp(x + 12, 0, width() - e.offsetWidth - 4) + 'px';
  e.style.top = y + 'px';
}
export function hideTip(): void { $('aim').style.display = $('tip').style.display = 'none'; }
export function aim(f: Khz, words: string): void {
  $('aim').style.display = 'block';
  $('aim').style.left = at(f) + '%';
  showTip(at(f) / 100 * width(), tipTop(), words);
}
/** The edges of what is lit up now, in kilohertz, or null. */
export let lit: [Khz, Khz] | null = null;
/** Light up what a click would open. */
export function highlight(f: Khz | null, s = f == null ? null : under(f)): void {
  const mode = s && modeFor(s), e = $('hover');
  $('scope').style.cursor = mode ? 'pointer' : '';
  e.style.display = mode ? 'block' : 'none';
  lightMark(mode ? s : null);
  lit = null;
  if (!s || !mode) return;
  const [a, b] = lit = pass({ mode, f: s.f, bw: MODES[mode].bw });
  e.style.left = at(a) + '%';
  e.style.width = (b - a) / view.w * 100 + '%';
}

// ---------- with the keyboard ----------
let aimed: Label | null = null; // one of those that have a name
/** The signal the keyboard is on, or null. */
export const aimedAt = (): Signal | null => aimed?.s ?? null;
/** Go to the next signal up the band, or down it, and around. Returns it, or null when there is none. */
export function step(up: boolean): Signal | null {
  const all = named();
  if (!all.length) { say(`Nothing found on ${theBand().name} yet`); return null; }
  const order = up ? all : all.reverse(), edge = up ? view.lo : view.lo + view.w, past = (k: Label) => aimed ? (k.middle - aimed.middle) * (up ? 1 : -1) > .04 : up ? k.middle >= edge : k.middle <= edge;
  const k = order.find(past) ?? order[0]!; // there is one
  aimed = k;
  if (!inView(k.middle)) center(k.middle);
  say(inWords(k));
  showAimed();
  return k.s;
}
/** Draw what the keyboard is on where it is now. */
export function showAimed(): void {
  if (!aimed) return;
  if (!inView(aimed.middle)) return hideAimed();
  highlight(aimed.s.f, aimed.s);
  showTip(at(aimed.middle) / 100 * width(), tipTop(), onScreen(aimed));
}
function hideAimed(): void { highlight(null); hideTip(); }
export function dropAim(): void { if (aimed) { aimed = null; hideAimed(); } }
