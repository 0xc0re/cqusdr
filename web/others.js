// Where the other listeners are: a mark on the waterfall for each place someone is tuned to.
// The server gives only frequencies and modes, so nobody is named.
import { on } from './connection.js';
import { MODES } from './modes.js';
import { openMark, receivers } from './receivers.js';
import { save, station, store } from './state.js';
import { at } from './view.js';
import { $, el, mhz, svg, text } from './util.js';

const NEAR = .3; // kilohertz: from here on someone hears the same as we do
let spots = [];
const box = el('div');
box.id = 'others';
$('scope').insertBefore(box, $('aim'));

on('tuned', (m) => { spots = m.spots.map((s) => ({ f: s.freq_hz / 1000, mode: modeOf(s), n: s.count })); drawOthers(); });
export function forgetOthers() { spots = []; drawOthers(); }

/** What it is called here: by its decoder if it reads text, or else by its sound. */
function modeOf({ mode, decoder }) {
  const names = Object.keys(MODES);
  return names.find((m) => decoder && MODES[m].decoder === decoder) ?? names.find((m) => MODES[m].mode === mode && !MODES[m].decoder) ?? (mode === 'cw' ? 'CW' : mode.toUpperCase());
}
const people = (n) => n === 1 ? 'Someone' : `${n} people`;

export function drawOthers() {
  const show = store.others && !!station.band, mine = new Map();
  const marks = !show ? [] : spots.filter((s) => {
    const r = receivers.find((q) => q.mode === s.mode && Math.abs(q.f - s.f) < NEAR);
    if (r) mine.set(r, (mine.get(r) ?? 0) + s.n);
    return !r && at(s.f) >= 0 && at(s.f) <= 100;
  });
  while (box.children.length > marks.length) box.lastChild.remove();
  while (box.children.length < marks.length) {
    const b = el('button'), face = svg('svg', { viewBox: '0 0 20 20', 'aria-hidden': 'true' });
    face.append(svg('circle', { cx: 10, cy: 6.5, r: 3.5 }), svg('path', { d: 'M3 18c0-4.500 3-7 7-7s7 2.500 7 7z' }));
    b.append(face, text('span', ''));
    b.onclick = () => { if (MODES[b.spot.mode]) openMark(b.spot); };
    box.append(b);
  }
  marks.forEach((s, i) => {
    const b = box.children[i], words = `${people(s.n)} listening here, ${mhz(s.f)} ${s.mode}`;
    b.spot = s;
    b.style.left = `${at(s.f)}%`;
    b.lastChild.textContent = s.n > 1 ? s.n : '';
    if (b.title !== words) { b.title = words; b.setAttribute('aria-label', `${words}. Listen, too`); }
  });
  // On our own frequency the tag says so, instead of a second mark on top of it.
  for (const r of receivers) {
    const n = mine.get(r) ?? 0, tag = r.probe.querySelector('.hd');
    if (n) { tag.dataset.with = `+${n}`; tag.title = `${people(n)} ${n === 1 ? 'is' : 'are'} listening here, too`; } else if (tag.dataset.with) { delete tag.dataset.with; tag.title = ''; }
  }
}

export function setupOthers() {
  const b = $('othersb'), show = () => b.setAttribute('aria-pressed', store.others);
  b.onclick = () => { store.others = !store.others; show(); drawOthers(); save(); };
  show();
}
