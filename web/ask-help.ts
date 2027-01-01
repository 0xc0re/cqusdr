// Asking for Help from anywhere in the page. It imports nothing of Help itself, so that every module can.
import { text } from './util.js';
import type { ModeName } from './modes.js';

type Opener = { place: (place: string | string[]) => void, mode: (mode: ModeName) => void };
let open: Opener = { place: () => {}, mode: () => {} };
/** What opens Help: `place(place)` and `mode(mode)`. */
export function setupHelp(more: Opener): void { open = more; }
/** `place` is a side window, a view or a page of the settings, or several of them, nearest first: the first that a topic tells about counts. */
export const askHelp = (place: string | string[]): void => open.place(place);
export const askAboutMode = (mode: ModeName): void => open.mode(mode);
/** The quiet "?" in a title. */
export function helpButton(place: string | string[], title: string): HTMLButtonElement {
  const b = text('button', '?', 'qm');
  b.title = `Help about ${title}`;
  b.setAttribute('aria-label', b.title);
  b.onclick = () => askHelp(place);
  return b;
}
