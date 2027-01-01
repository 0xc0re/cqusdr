// The sound and the captions on this device.
import { setVolume } from './audio.js';
import { applyLines, showCC } from './captions.js';
import { levelBar, paintLevel } from './levels.js';
import { retune } from './link.js';
import { receivers } from './receivers.js';
import { own, part } from './settings-kit.js';
import { save, station, store } from './state.js';
import { askServer } from './view.js';
import { $ } from './util.js';

/** The same bar as in the menu, and both show the same. */
function turnVolume(v: number): void {
  store.volume = v;
  setVolume(v);
  for (const i of document.querySelectorAll<HTMLInputElement>('#vol,#set [data-k=volume]')) if (+i.value !== v) { i.value = String(v); paintLevel(i); }
  save();
}
export function soundPage(): HTMLElement[] {
  const bar = levelBar('Volume', 'volume'), i = bar.querySelector('input')!; // levelBar() put it there
  i.defaultValue = String(store.volume);
  paintLevel(i);
  i.addEventListener('input', () => turnVolume(+i.value));
  bar.dataset.name = 'Volume';
  // Only some browsers know what they are connected by.
  const mobile = navigator.connection?.type === undefined ? [] : [own('thrifty', 'Save mobile data', 'Coarser pictures away from Wi-Fi. The sound stays as it is.', () => askServer(true))];
  return [bar, ...part('Sound'), own('even', 'Even loudness', 'Weak and strong voices are about as loud', () => { for (const r of receivers) retune(r); }), ...mobile,
    ...(station.features.has('captions') ? [...part('Captions'), own('captions', 'Show captions', 'The same as the Captions button below the waterfall', () => showCC()), own('captionLines', 'Several lines instead of one', '', applyLines)] : [])];
}
export const setupVolume = (): void => { const i = $('vol'); i.addEventListener('input', () => turnVolume(+i.value)); };
