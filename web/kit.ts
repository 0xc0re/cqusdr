// The Modes window: every mode this station can do. Click one, or drag it onto a signal.
import { GROUPS, MODES, available, missing, tooWide } from './modes.js';
import { openMode } from './receivers.js';
import { aim, hideTip } from './scope.js';
import { settle, snap } from './signals.js';
import { theBand } from './state.js';
import { freqAt } from './view.js';
import { openSide, shutSide, side } from './windows.js';
import { $, el, mhz, sideways, small, tap, text } from './util.js';
import type { ModeName } from './modes.js';
import type { SideWindow } from './windows.js';

const win: SideWindow = side('kit', 'All modes', 70, 470, 330, () => shutSide(win));
const ask = el('div', 'ask'), find = el('input'), list = el('div', 'hits');
find.placeholder = 'Find a mode: voice, chat, Morse';
find.setAttribute('aria-label', 'Find a mode');
find.autocomplete = 'off';
find.oninput = draw;
ask.append(find);
win.body.append(ask, list);

export function toggleKit(): void { if (win.on) return shutSide(win); openSide(win); draw(); }

function draw(): void {
  const wanted = find.value.trim().toLowerCase(), here = available(), out: HTMLElement[] = [];
  for (const [group, names] of GROUPS) {
    const hits = names.filter((m) => (here.includes(m) || missing(m)) && `${group} ${m} ${MODES[m].about}`.toLowerCase().includes(wanted));
    if (!hits.length) continue;
    const grid = el('div', 'grid');
    for (const mode of hits) {
      const b = el('button', 'tool'), gone = missing(mode), why = gone || tooWide(mode);
      b.title = gone ? `Not on this station: ${gone}` : why ? `This needs a wider band than ${theBand().name}` : tap('Click for the strongest one, or drag onto a signal');
      b.disabled = !!why;
      b.append(text('b', mode), text('small', gone ? 'Not on this station' : why ? 'Needs a wider band' : MODES[mode].about));
      if (!why) dragMode(b, mode);
      grid.append(b);
    }
    out.push(text('h3', group), grid);
  }
  if (!out.length) out.push(text('p', `No mode matches “${find.value.trim()}”.`));
  list.replaceChildren(...out);
}

function dragMode(b: HTMLButtonElement, mode: ModeName): void {
  let ghost: HTMLElement | null = null, from: [x: number, y: number] | null = null, dragged = false;
  const over = (k: PointerEvent): boolean => { const box = $('scope').getBoundingClientRect(); return k.clientX > box.left && k.clientX < box.right && k.clientY > box.top && k.clientY < box.bottom && !(small.matches && document.elementFromPoint(k.clientX, k.clientY)?.closest('#bench')); };
  const stop = () => { ghost?.remove(); ghost = null; from = null; hideTip(); };
  b.onpointerdown = (k) => { if (k.button) return; from = [k.clientX, k.clientY]; dragged = false; b.setPointerCapture(k.pointerId); };
  b.onpointermove = (k) => {
    if (!from) return;
    const way = sideways(k.clientX - from[0], k.clientY - from[1]);
    // A finger going up or down scrolls the list.
    if (!ghost && way != null && (way || k.pointerType !== 'touch')) { dragged = true; ghost = text('div', mode, 'ghost'); document.body.append(ghost); }
    if (!ghost) return;
    ghost.style.left = k.clientX + 'px';
    ghost.style.top = k.clientY + 'px';
    if (!over(k)) return hideTip();
    const near = freqAt(k.clientX, k.clientY), s = snap(mode, near), f = s?.f ?? settle(mode, near);
    aim(f, s ? `${mode} signal at ${mhz(f)}` : `${mhz(f)} MHz`);
  };
  b.onpointerup = (k) => { if (ghost && over(k)) openMode(mode, freqAt(k.clientX, k.clientY)); stop(); };
  b.onpointercancel = stop;
  b.onclick = () => { if (dragged) dragged = false; else openMode(mode); };
}
