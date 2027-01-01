// Where the other listeners are: a mark on the waterfall for each place someone is tuned to.
// The server gives only frequencies and modes, so nobody is named.
import { on } from './connection.js';
import { MODES, isMode, modeNames } from './modes.js';
import { openMark, receivers } from './receivers.js';
import { layTags } from './receiver-window.js';
import { station, store } from './state.js';
import { at } from './view.js';
import { $, el, mhz, svg, text } from './util.js';
import type { TunedSpot } from './protocol-types.js';
import type { ReceiverWindow } from './windows.js';

/** Where `n` others are. The mode is a name of modes.ts, unless this page doesn't know that one. */
type Tuned = { f: Khz, mode: string, n: number };
type Face = HTMLButtonElement & { spot?: Tuned };

const NEAR = .3; // kilohertz: from here on someone hears the same as we do
let spots: Tuned[] = [];
const box = el('div');
box.id = 'others';
$('scope').insertBefore(box, $('aim'));

on('tuned', (m) => { spots = m.spots.map((s) => ({ f: s.freq_hz / 1000, mode: modeOf(s), n: s.count })); drawOthers(); });
export function forgetOthers(): void { spots = []; drawOthers(); }

/** What it is called here: by its decoder if it reads text, or else by its sound. */
function modeOf({ mode, decoder }: TunedSpot): string {
  return modeNames.find((m) => decoder && MODES[m].decoder === decoder) ?? modeNames.find((m) => MODES[m].mode === mode && !MODES[m].decoder) ?? (mode === 'cw' ? 'CW' : mode.toUpperCase());
}
const people = (n: number): string => n === 1 ? 'Someone' : `${n} people`;

export function drawOthers(): void {
  const show = store.others && !!station.band, mine = new Map<ReceiverWindow, number>(), ours: ReceiverWindow[] = receivers;
  const marks = !show ? [] : spots.filter((s) => {
    const r = ours.find((q) => q.mode === s.mode && Math.abs(q.f - s.f) < NEAR);
    if (r) mine.set(r, (mine.get(r) ?? 0) + s.n);
    return !r && at(s.f) >= 0 && at(s.f) <= 100;
  });
  while (box.children.length > marks.length) box.lastChild?.remove();
  while (box.children.length < marks.length) {
    const b: Face = el('button'), face = svg('svg', { viewBox: '0 0 20 20', 'aria-hidden': 'true' });
    face.append(svg('circle', { cx: 10, cy: 6.5, r: 3.5 }), svg('path', { d: 'M3 18c0-4.500 3-7 7-7s7 2.500 7 7z' }));
    b.append(face, text('span', ''));
    b.onclick = () => { const s = b.spot; if (s && isMode(s.mode)) openMark({ f: s.f, mode: s.mode }); };
    box.append(b);
  }
  marks.forEach((s, i) => {
    const b = box.children[i] as Face, words = `${people(s.n)} listening here, ${mhz(s.f)} ${s.mode}`;
    b.spot = s; // there is one for each now, all made above
    b.style.left = `${at(s.f)}%`;
    b.lastChild!.textContent = s.n > 1 ? String(s.n) : '';
    if (b.title !== words) { b.title = words; b.setAttribute('aria-label', `${words}. Listen, too`); }
  });
  // On our own frequency the tag says so, instead of a second mark on top of it.
  for (const r of ours) {
    const n = mine.get(r) ?? 0, tag = r.probe.querySelector<HTMLElement>('.hd')!; // receiver-window.ts puts it there
    if (n) { tag.dataset.with = `+${n}`; tag.title = `${people(n)} ${n === 1 ? 'is' : 'are'} listening here, too`; } else if (tag.dataset.with) { delete tag.dataset.with; tag.title = ''; }
  }
  layTags(); // they may be wider now
}
