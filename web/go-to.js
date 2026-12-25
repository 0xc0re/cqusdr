// Go to a frequency or a saved name by typing it. The key G opens it from anywhere.
import { ask as askBand } from './bands.js';
import { allMarks, goToMark } from './bookmarks.js';
import { MODES } from './modes.js';
import { goTo } from './receivers.js';
import { station } from './state.js';
import { wholeBand } from './view.js';
import { $, el, mhz, say, text } from './util.js';

const MOST = 8;
const box = $('goto'), input = el('input'), list = el('div', 'hits');
let before = null;
Object.assign(input, { placeholder: 'Frequency or bookmark', autocomplete: 'off', spellcheck: false, maxLength: 60 });
input.setAttribute('aria-label', 'Go to a frequency in kHz or MHz, or a bookmark\'s name');
const form = el('div', 'ask');
form.append(input);
box.append(form, list);

const OTHER_NAMES = { MORSE: 'CW', SSB: (f) => f < 10_000 && !(f >= 5300 && f < 5410) ? 'LSB' : 'USB' };
/** The frequencies in kilohertz that somebody can mean: "7200", "7.2", "7,2 MHz", "3,860.5", and with a
 *  mode after it "3885 am". */
export function readings(words) {
  const [, number, unit, name] = /^([\d.,]{1,20})\s*(khz|mhz|ghz)?\s*(\p{L}[\p{L}\d ,-]*)?$/iu.exec(words.trim()) ?? [];
  if (!number) return [];
  // A comma that three digits and a point follow only makes a long number easier to read.
  const plain = /^\d{1,3}(,\d{3})+\.\d+$/.test(number) ? number.replaceAll(',', '') : number.replace(',', '.');
  if (!/^\d{1,9}(\.\d{1,9})?$/.test(plain)) return [];
  const called = name?.trim().toUpperCase(), other = OTHER_NAMES[called], known = Object.keys(MODES).find((m) => m.toUpperCase() === called);
  if (called && !known && !other) return [];
  const n = +plain, all = unit ? [n * { khz: 1, mhz: 1e3, ghz: 1e6 }[unit.toLowerCase()]] : [n, n * 1e3];
  return all.filter((f) => f > 0).map((f) => Math.round(f * 1e5) / 1e5).map((f) => ({ f, mode: known ?? (typeof other === 'function' ? other(f) : other) }));
}
const bandOf = (f) => [station.band, ...station.bands].find((b) => f >= b.lo && f <= b.hi);
const squeezed = (words) => words.toLowerCase().replace(/\s+/g, '');

function choices() {
  const words = input.value.trim(), wanted = words.toLowerCase();
  if (!wanted) return [];
  const known = readings(words).map((c) => ({ ...c, band: bandOf(c.f) })).filter((c) => c.band).sort((a, b) => (b.band === station.band) - (a.band === station.band));
  const here = (f) => f >= station.band.lo && f <= station.band.hi;
  const place = (b) => b.id === station.band.id ? '' : `Moves the radio to ${b.name}`;
  const out = known.map(({ f, mode, band }) => ({ name: `${mhz(f)} MHz${mode ? ` ${mode}` : ''}`, why: place(band), go: () => here(f) ? goTo(f, mode) : goToMark({ f, mode }) }));
  const marks = allMarks().filter((m) => m.n.toLowerCase().includes(wanted)).sort((a, b) => here(b.f) - here(a.f) || b.n.toLowerCase().startsWith(wanted) - a.n.toLowerCase().startsWith(wanted));
  for (const m of marks) if (bandOf(m.f)) out.push({ name: m.n, why: [`${mhz(m.f)} ${m.mode}`, place(bandOf(m.f))].filter(Boolean).join('. '), mark: true, go: () => goToMark(m) });
  for (const b of station.bands) {
    const name = squeezed(b.name);
    if (b.id === station.band.id ? name === squeezed(words) : name.startsWith(squeezed(words))) out.push({ name: b.name, why: place(b) || 'On now', go: () => b.id === station.band.id ? wholeBand() : askBand(b) });
  }
  return out.slice(0, MOST);
}
function draw() {
  const words = input.value.trim(), found = choices(), [first] = found;
  list.replaceChildren(...found.map((c) => {
    const b = el('button');
    b.append(text('span', c.name), text('small', c.why));
    b.onclick = () => { close(); c.go(); };
    return b;
  }));
  if (first) return say(`Enter for ${first.name}. ${first.why}`);
  const all = readings(words).map((c) => c.f), f = words && all.length ? all.find((q) => q >= 1000) ?? all[0] : null;
  const why = !words ? 'For example 7200, 14.074 or a name you saved.' : f ? `No band of this station covers ${mhz(f)} MHz.` : `Nothing is called “${words}”.`;
  list.append(text('p', why));
  if (words) say(why);
}
/** Open it, with these words in it already. With `ifKnown` only for a frequency
 *  or band of this station, and it returns false for anything else. */
export function openGoTo(words = '', ifKnown) {
  if (!station.band) return false;
  input.value = words;
  if (ifKnown && choices().every((c) => c.mark)) return false;
  if (box.hidden) before = document.activeElement;
  box.hidden = false;
  draw();
  input.focus();
  return true;
}
function close() {
  if (box.hidden) return;
  const inside = box.contains(document.activeElement);
  box.hidden = true;
  if (inside) (before?.isConnected ? before : $('scope')).focus({ preventScroll: true });
  before = null;
}
input.oninput = draw;
box.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { e.stopPropagation(); close(); }
  if (e.key === 'Enter' && e.target === input) { e.preventDefault(); list.querySelector('button')?.click(); }
  const step = { ArrowDown: 1, ArrowUp: -1 }[e.key];
  if (!step) return;
  e.preventDefault();
  const all = [input, ...list.querySelectorAll('button')];
  all[(all.indexOf(document.activeElement) + step + all.length) % all.length].focus();
});
addEventListener('pointerdown', (e) => { if (!box.contains(e.target)) close(); }, true);
