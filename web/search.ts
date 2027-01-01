// Search what was said or decoded, then go back and hear it. Shown only where the server offers it.
import { on, send } from './connection.js';
import { live, reach, seek, timeOf } from './clock.js';
import { openAt } from './receivers.js';
import { theBand } from './state.js';
import { setMarks } from './timeline.js';
import { center, inView } from './view.js';
import { openSide, shutSide, side } from './windows.js';
import { ago, el, mhz, say as sayAloud, tap, text } from './util.js';
import type { Payload } from './protocol-types.js';
import type { SideWindow } from './windows.js';

const win: SideWindow = side('mem', 'Search', 70, 420, 270, () => { shutSide(win); setMarks([]); });
const ask = el('div', 'ask'), box = el('input'), list = el('div', 'hits');
let timer = 0;
Object.assign(box, { placeholder: 'A word or a call sign', autocomplete: 'off' });
box.setAttribute('aria-label', 'Search what was said or decoded');
ask.append(box);
win.body.append(ask, list);
/** Messages may go sooner than the radio itself, and only the owner's settings know when. So this is the most there is. */
function atMost(): string { const s = reach(); return s < 90 ? `at most the last ${Math.max(1, Math.round(s))} seconds` : `at most the last ${Math.round(s / 60)} minutes`; }
const say = (words: string): void => { list.replaceChildren(text('p', words)); sayAloud(words); };

box.oninput = () => { clearTimeout(timer); timer = setTimeout(search, 250); };
box.onkeydown = (e) => { if (e.key === 'Enter') list.querySelector('button')?.click(); };

export function toggleSearch(): void { if (win.on) return win.close(); openSearch(); }
export function openSearch(): void { openSide(win); search(); box.focus(); }
/** Somebody else is at the page now: what was found may not be for them. */
export function forgetSearch(): void { clearTimeout(timer); box.value = ''; list.replaceChildren(); setMarks([]); if (win.on) search(); }
// It was emptied while Help had its place.
win.news = () => { if (!list.firstChild) search(); };
function search(): void {
  const query = box.value.trim();
  if (query) { send('search', { query }); return; }
  setMarks([]);
  say(tap('Type a word or a call sign. Click a result to go back and hear that moment.') + ` The station keeps ${atMost()}.`);
}

const wordsOf = (p: Payload): string => p.type === 'words' ? p.words.map((w) => w.text).join(' ') : 'text' in p ? p.text : '';
on('results', ({ query, hits }) => {
  if (query !== box.value.trim()) return;
  const found = hits.flatMap((h) => { const ms = timeOf(h.at), words = wordsOf(h.payload); return ms == null || !words ? [] : [{ ms, f: h.freq_hz / 1000, words }]; });
  setMarks(found.map((h) => h.ms));
  if (!found.length) return say(`Nobody on ${theBand().name} said “${query}” in what the station still keeps, ${atMost()}.`);
  sayAloud(found.length === 1 ? '1 result' : `${found.length} results`);
  list.replaceChildren(...found.slice(0, 50).map((h) => {
    const b = el('button'), line = el('span'), i = h.words.toLowerCase().indexOf(query.toLowerCase());
    if (i < 0) line.append(h.words); else line.append((i > 34 ? '…' : '') + h.words.slice(Math.max(0, i - 34), i), text('mark', h.words.slice(i, i + query.length)), h.words.slice(i + query.length, i + 80));
    line.append(text('small', ` ${mhz(h.f)}`));
    b.append(text('span', ago((live() - h.ms) / 1000)), line);
    b.title = 'Go back and hear this';
    b.onclick = () => { seek((live() - h.ms) / 1000); openAt(h.f); if (!inView(h.f)) center(h.f); };
    return b;
  }));
});
