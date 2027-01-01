// Go to a frequency or a saved name by typing it. The key G opens it from anywhere.
import { ask as askBand } from './bands.js';
import { allMarks, goToMark } from './bookmarks.js';
import { readings } from './frequencies.js';
import { goTo } from './receivers.js';
import { station, theBand } from './state.js';
import { wholeBand } from './view.js';
import { leaveWhole } from './whole.js';
import { $, el, giveBack, mhz, say, text } from './util.js';
import type { Band } from './state.js';

/** One of the list: what it is called, more about it, and what it does. `mark`: a bookmark. */
type Choice = { name: string, why: string, mark?: true, go: () => void };

const MOST = 8;
const box = $('goto'), input = el('input'), list = el('div', 'hits');
let before: HTMLElement | null = null; // what had the keyboard
Object.assign(input, { placeholder: 'Frequency or bookmark', autocomplete: 'off', spellcheck: false, maxLength: 60 });
input.setAttribute('aria-label', 'Go to a frequency in kHz or MHz, or a bookmark\'s name');
const form = el('div', 'ask');
form.append(input);
box.append(form, list);

const bandOf = (f: Khz): Band | undefined => [theBand(), ...station.bands].find((b) => f >= b.lo && f <= b.hi);
const squeezed = (words: string): string => words.toLowerCase().replace(/\s+/g, '');

function choices(): Choice[] {
  const words = input.value.trim(), wanted = words.toLowerCase();
  if (!wanted) return [];
  const current = theBand(), first = (is: boolean) => is ? 0 : 1;
  const known = readings(words).flatMap((c) => { const band = bandOf(c.f); return band ? [{ ...c, band }] : []; }).sort((a, b) => first(a.band === current) - first(b.band === current));
  const here = (f: Khz) => f >= current.lo && f <= current.hi;
  const place = (b: Band) => b.id === current.id ? '' : `Moves the radio to ${b.name}`;
  const out: Choice[] = known.map(({ f, mode, band }) => ({ name: `${mhz(f)} MHz${mode ? ` ${mode}` : ''}`, why: place(band), go: () => here(f) ? goTo(f, mode) : goToMark({ f, mode }) }));
  const marks = allMarks().filter((m) => m.n.toLowerCase().includes(wanted)).sort((a, b) => first(here(a.f)) - first(here(b.f)) || first(a.n.toLowerCase().startsWith(wanted)) - first(b.n.toLowerCase().startsWith(wanted)));
  for (const m of marks) { const band = bandOf(m.f); if (band) out.push({ name: m.n, why: [`${mhz(m.f)} ${m.mode}`, place(band)].filter(Boolean).join('. '), mark: true, go: () => goToMark(m) }); }
  for (const b of station.bands) {
    const name = squeezed(b.name);
    if (b.id === current.id ? name === squeezed(words) : name.startsWith(squeezed(words))) out.push({ name: b.name, why: place(b) || 'On now', go: () => { if (b.id !== theBand().id) return askBand(b); leaveWhole(); wholeBand(); } });
  }
  return out.slice(0, MOST);
}
function draw(): void {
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
export function openGoTo(words = '', ifKnown?: boolean): boolean {
  if (!station.band) return false;
  input.value = words;
  if (ifKnown && choices().every((c) => c.mark)) return false;
  if (box.hidden) before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  box.hidden = false;
  draw();
  input.focus();
  return true;
}
function close(): void {
  if (box.hidden) return;
  const inside = box.contains(document.activeElement);
  box.hidden = true;
  if (inside) giveBack(before?.isConnected ? before : $('scope'));
  before = null;
}
input.oninput = draw;
box.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') { e.stopPropagation(); close(); }
  if (e.key === 'Enter' && e.target === input) { e.preventDefault(); list.querySelector('button')?.click(); }
  const step = e.key === 'ArrowDown' ? 1 : e.key === 'ArrowUp' ? -1 : 0;
  if (!step) return;
  e.preventDefault();
  const all = [input, ...list.querySelectorAll('button')];
  all[(all.findIndex((b) => b === document.activeElement) + step + all.length) % all.length]!.focus(); // the field is always one of them
});
addEventListener('pointerdown', (e) => { if (!(e.target instanceof Node && box.contains(e.target))) close(); }, true);
