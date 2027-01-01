// What somebody new is told, once: that signals can be clicked, and where to see the page in use.
import { isTeam, save, store } from './state.js';
import { $, coarse, toast } from './util.js';
import { placeAll } from './windows.js';

export function setupFirst(): void {
  const [how, shut] = $('first').querySelectorAll('button'); // index.html has these two in it, and a span
  how!.onclick = showFilm;
  shut!.onclick = () => { metPage(); $('scope').focus({ preventScroll: true }); };
  coarse.addEventListener('change', drawFirst);
  // The style hides it at the door and in other views, so only its size tells when it can be seen.
  new ResizeObserver(() => {
    document.documentElement.classList.toggle('told', $('first').checkVisibility()); // then nothing else has to say it
    placeAll(); // the windows keep clear of it
  }).observe($('first'));
}
/** They picked a signal by themselves, or don't want to be told. What the page opened doesn't count. */
export function metPage(): void {
  if (store.met) return;
  store.met = true;
  save();
  drawFirst();
}
/** At the front door and in other views the style hides it. Who runs the station knows it. */
export function drawFirst(): void {
  $('first').querySelector('span')!.textContent = coarse.matches ? 'Tap a signal.' : 'Click a signal to hear it.';
  $('first').hidden = store.met || isTeam();
}
/** The window for it comes when it is first asked for. */
export async function showFilm(): Promise<void> {
  try { (await import('./film.js')).openFilm(); } catch (e) { toast(`The film could not be loaded: ${e instanceof Error ? e.message : String(e)}. Reload the page to try again.`); }
}
