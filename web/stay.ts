// Words that stay on the screen, and the end of a visit: a limit on time, or a page nobody touches.
import { reconnect } from './connection.js';
import { askServer } from './view.js';
import { $, say } from './util.js';

const LATELY = 60_000;
let touched = Date.now(), asked = false;

/** Shown until something else happens. `act` is what the button called `name` does. */
export function notice(words: string, name?: string, act?: () => void): void {
  const e = $('notice'), b = e.querySelector('button')!; // index.html has both in it
  e.querySelector('span')!.textContent = words;
  b.hidden = !name;
  b.textContent = name ?? '';
  b.onclick = act ?? null;
  e.hidden = false;
}
export function hideNotice(): void { $('notice').hidden = true; asked = false; }

/** The server lets this page go. Coming back takes one click and keeps the windows. */
export function farewell(reason: string): void {
  notice(reason, 'Come back', () => { notice('One moment…'); reconnect(); });
}

/** Whether this message of the server is about staying, and was dealt with here. */
export function aboutStaying(words: string): boolean {
  if (words.startsWith('Your time here ends')) { notice(words, 'All right', hideNotice); say(words); return true; }
  if (!words.startsWith('Are you still there?')) return false;
  // Moving the pointer over the page tells the server nothing, but somebody is there.
  if (Date.now() - touched < LATELY) here();
  else { asked = true; notice(words, 'I am here', here); say(words); }
  return true;
}
function here(): void { if (asked) hideNotice(); askServer(true); }

for (const kind of ['pointerdown', 'pointermove', 'wheel', 'keydown']) {
  addEventListener(kind, () => { touched = Date.now(); if (asked) here(); }, { capture: true, passive: true });
}
