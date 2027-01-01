// A radio is left on while people do something else: controls on the lock screen of a phone,
// and nothing but the sound while nobody looks.
import { isOn, listen, onListening, wantsSound } from './audio.js';
import { MODES, isVoice } from './modes.js';
import { findVoice, hearAgain, selected } from './receivers.js';
import { station } from './state.js';
import { rest } from './view.js';
import type { ReceiverWindow } from './windows.js';

const UNSEEN = 10_000; // milliseconds, so that a look into another tab changes nothing
const session = navigator.mediaSession;
let shown = '', resting = 0;

/** What the selected receiver is on, as in "3.860 MHz, voice". */
function title(r: ReceiverWindow | null = selected): string {
  if (!r) return station.band?.name ?? '';
  const megahertz = (r.f / 1000).toFixed(5).replace(/0{1,2}$/, '');
  return `${megahertz} MHz, ${isVoice(r.mode) ? 'voice' : MODES[r.mode].kind}`;
}

/** The title follows wherever the receiver goes, whoever tuned it. */
function tell(): void {
  const words = title(), key = `${words}\n${station.name}`;
  if (!station.name || key === shown) return;
  shown = key;
  session.metadata = new MediaMetadata({
    title: words, artist: station.name,
    artwork: [{ src: new URL('./icon.png', import.meta.url).href, sizes: '512x512', type: 'image/png' }],
  });
}

function setupControls(): void {
  const act = (name: MediaSessionAction, does: MediaSessionActionHandler) => { try { session.setActionHandler(name, does); } catch { /* not every browser knows every button */ } };
  act('play', () => listen(true));
  act('pause', () => listen(false));
  act('stop', () => listen(false));
  act('previoustrack', () => hearAgain());
  act('nexttrack', () => { if (station.band) findVoice(); tell(); });
  onListening((on) => { session.playbackState = on ? 'playing' : 'paused'; tell(); });
  setInterval(tell, 1000);
}

function seen(): void {
  clearTimeout(resting);
  if (document.hidden) { resting = setTimeout(() => rest(true), UNSEEN); return; }
  rest(false);
  // A call or another program may have stopped the sound meanwhile.
  if (wantsSound() && !isOn()) listen(true, true);
}

export function setupLockScreen(): void {
  if (session && globalThis.MediaMetadata) setupControls();
  document.addEventListener('visibilitychange', seen);
  if (document.hidden) seen();
}
