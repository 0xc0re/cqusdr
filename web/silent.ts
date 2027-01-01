// What to say while no radio works, such as on the first start, and where its owner goes from there.
import { lastRow } from './clock.js';
import { isHelper, station } from './state.js';
import { $ } from './util.js';

/** No band is on, so nothing can be heard whatever is picked. */
export const isSilent = (): boolean => station.bands.length > 0 && !station.bands.some((b) => b.on);

let act: () => void = () => {};
$('silent').querySelector('button')!.onclick = () => act(); // index.html has it and the words there

export function drawSilent(openSettings: () => void, openSignIn: () => void): void {
  const box = $('silent'), owner = station.role === 'owner', words = `No radio is working right now.${owner ? '' : ' The sound comes by itself when one does.'}`;
  act = owner ? openSettings : openSignIn;
  // The front door says it already, and asks the same. If the radio stopped while people were
  // listening, line.ts says since when.
  box.hidden = !isSilent() || !$('hello').hidden || lastRow() != null;
  if (box.hidden) return;
  if (box.querySelector('span')!.textContent !== words) box.querySelector('span')!.textContent = words;
  // A helper is signed in, and can't set up radios.
  box.querySelector('button')!.hidden = isHelper();
  box.querySelector('button')!.textContent = owner ? 'Set up a radio' : 'Sign in';
}
