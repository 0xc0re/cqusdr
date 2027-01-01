// A list of repeaters from a file of the owner's: shown first, then added to everyone's bookmarks.
import { el, mhz, text } from './util.js';
import type { Bookmark, RepeatersPreview } from './protocol-types.js';

const MOST_SHOWN = 100;
const NEAR = [25, 50, 100, 200, 400];

/** What the file has and buttons to add it. `add` takes the chosen ones; `done` ends it. */
export function repeaterOffer({ found, left_out, known, too_many, needs_grid }: RepeatersPreview, add: (chosen: Bookmark[]) => Promise<boolean>, done: () => void): HTMLElement {
  const box = el('div', 'offer'), measured = found.some((b) => b.km != null), list = el('div'), buttons = el('div', 'do');
  // Most people hear repeaters up to about 50 km away.
  let within = measured && found.some((b) => b.km != null && b.km <= 50) ? 50 : 0;
  const chosen = () => within ? found.filter((b) => b.km != null && b.km <= within) : found;
  const notes = [known && `${known} are there already.`, left_out && `${left_out} lines have no frequency or a mode this station can't receive.`, too_many && `${too_many} more don't fit: there is room for 3000 bookmarks.`, needs_grid && 'With your grid square, on the Station page of the settings, you would see how far away they are.'].filter((n) => typeof n === 'string');
  const draw = () => {
    const now = chosen(), go = text('button', now.length ? now.length === 1 ? 'Add this one' : `Add these ${now.length}` : 'Nothing to add', 'go'), no = text('button', 'Cancel');
    list.replaceChildren(...now.slice(0, MOST_SHOWN).map((b) => {
      const line = el('p');
      line.append(text('span', mhz(b.freq_hz / 1000)), text('b', b.name), text('small', [b.mode, b.km != null && `${b.km} km`].filter(Boolean).join(', ')));
      return line;
    }));
    if (now.length > MOST_SHOWN) list.append(text('p', `And ${now.length - MOST_SHOWN} more.`));
    go.disabled = !now.length;
    go.onclick = async () => { go.disabled = true; if (await add(now)) done(); else go.disabled = false; };
    no.onclick = done;
    buttons.replaceChildren(no, go);
  };
  box.append(text('h3', `${found.length} in that file`), text('p', 'What you add shows in everyone\'s bookmarks.'), ...notes.map((n) => text('p', n)));
  if (measured) {
    const s = el('select');
    s.setAttribute('aria-label', 'How far away');
    s.append(...[...NEAR.map((km): [number, string] => [km, `Up to ${km} km away`]), [0, 'All of them'] as const].map(([v, name]) => Object.assign(text('option', name), { value: String(v) })));
    s.value = String(within);
    s.onchange = () => { within = +s.value; draw(); };
    box.append(s);
  }
  draw();
  box.append(buttons, list);
  return box;
}
