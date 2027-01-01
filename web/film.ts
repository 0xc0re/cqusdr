// The film of the page in use, in a window over it. It is loaded only here, and played from memory, as
// the station sends files only whole and Safari asks for parts of a video that has an address.
import { openHelp } from './help.js';
import { offWayBack, onWayBack } from './way-back.js';
import { calm, el, hit, say, small, tap, text } from './util.js';

const PATIENCE = 15_000; // milliseconds without anything new
const KIND = 'video/webm; codecs="vp9"';
/** What is written in the picture, for those who can't see it. */
const SCENES = ['Click a signal to hear it.', '3D turns the waterfall into a landscape.', 'Click another signal. Each gets a receiver of its own.', 'Drag the timeline to hear what was on before.', 'Click Live to come back.', 'The radio is shared. The menu says whom another band moves.'];
const box = el('dialog'), title = text('h2', 'How it works'), shut = text('button', '×', 'x'), stage = el('div', 'stage'), play = text('button', 'Pause', 'play');
let video: HTMLVideoElement | null = null, asked: AbortController | null = null, address = '';
box.id = 'film';
box.setAttribute('aria-label', 'How it works');
shut.setAttribute('aria-label', 'Close');
shut.title = 'Close';
const head = el('header');
head.append(title, play, shut);
box.append(head, stage);
document.body.append(box);
shut.onclick = close;
const turn = () => { if (video?.paused) start(); else video?.pause(); };
play.onclick = turn;
box.addEventListener('cancel', (e) => { e.preventDefault(); close(); });
stage.tabIndex = -1; // has the keyboard as long as no button does
/** The keys of the page rest meanwhile, also while nothing in here has the keyboard. */
function keys(e: KeyboardEvent): void {
  const down = e.type === 'keydown';
  // Closed by Escape: that key is still ours until it comes up, or holding it would close more than the film.
  if (!box.open && !(e.key === 'Escape' && (e.repeat || !down))) return letGo();
  if (down && e.key === 'Escape') { e.preventDefault(); if (box.open) { close(); listen(); } }
  if (down && e.key === ' ' && !hit(e)?.closest('#film button')) { e.preventDefault(); if (!e.repeat) turn(); }
  e.stopImmediatePropagation();
  if (!box.open && !down) letGo();
}
const listen = () => { for (const kind of ['keydown', 'keyup'] as const) addEventListener(kind, keys, true); };
const letGo = () => { for (const kind of ['keydown', 'keyup'] as const) removeEventListener(kind, keys, true); };
box.addEventListener('click', (e) => { if (e.target === box) close(); });

export function openFilm(): void {
  if (box.open) return;
  box.showModal();
  listen();
  if (small.matches) onWayBack('film', close);
  load();
}
function close(): void {
  asked?.abort();
  video?.pause();
  video = null;
  forget();
  stage.replaceChildren();
  letGo();
  offWayBack('film');
  box.close(); // gives the keyboard back
}
function forget(): void { if (address) URL.revokeObjectURL(address); address = ''; }
const start = () => video?.play().catch(() => { play.textContent = 'Play'; });

async function load(): Promise<void> {
  const mine = asked = new AbortController(), upright = small.matches && innerHeight > innerWidth, wait = text('p', 'Loading…');
  forget();
  play.hidden = true;
  stage.replaceChildren(wait);
  stage.focus({ preventScroll: true });
  const v = el('video');
  Object.assign(v, { muted: true, loop: true, playsInline: true });
  v.className = upright ? 'upright' : '';
  v.setAttribute('role', 'img');
  v.setAttribute('aria-label', `The page in use, without sound. ${tap(SCENES.join(' '))}`);
  try {
    if (!v.canPlayType(KIND)) throw new Error('this browser does not play WebM videos');
    const film = await fetchWhole(new URL(upright ? 'film-phone.webm' : 'film-pc.webm', import.meta.url), mine, (words) => { wait.textContent = words; });
    if (mine !== asked || !box.open) return;
    v.src = address = URL.createObjectURL(film);
    // On the page, and not waiting for a picture, as an iPhone that saves power has none before it plays.
    stage.append(v);
    v.load();
    await new Promise((ok, fail) => {
      v.onloadedmetadata = ok;
      v.onerror = () => fail(new Error(v.error?.message || 'this browser can not play it'));
      setTimeout(() => fail(new Error(`this browser did not open it within ${PATIENCE / 1000} s`)), PATIENCE);
    });
  } catch (e) {
    if (mine === asked && box.open) tellFailed(e instanceof Error ? e.message : String(e));
    return;
  }
  if (mine !== asked || !box.open) return;
  video = v;
  v.onplay = v.onpause = () => { play.textContent = v.paused ? 'Play' : 'Pause'; };
  v.onclick = turn;
  play.textContent = 'Play';
  play.hidden = false;
  wait.remove();
  if (!calm.matches) start();
}
async function fetchWhole(url: URL, mine: AbortController, tell: (words: string) => void): Promise<Blob> {
  let late = 0;
  const still = () => { clearTimeout(late); late = setTimeout(() => mine.abort(new Error(`the station sent nothing for ${PATIENCE / 1000} s`)), PATIENCE); };
  try {
    still();
    const reply = await fetch(url, { signal: mine.signal });
    if (!reply.ok) throw new Error(`HTTP ${reply.status}`);
    if (!reply.body) throw new Error('the station sent nothing');
    const all = Number(reply.headers.get('content-length')), reader = reply.body.getReader(), parts: Uint8Array<ArrayBuffer>[] = [];
    for (let had = 0; ;) {
      const { done, value } = await reader.read();
      if (done) break;
      still();
      parts.push(value);
      had += value.length;
      tell(all ? `Loading, ${(had / 1e6).toFixed(1)} of ${(all / 1e6).toFixed(1)} MB` : 'Loading…');
    }
    return new Blob(parts, { type: 'video/webm' });
  } finally { clearTimeout(late); }
}
function tellFailed(why: string): void {
  const words = `The film could not be shown: ${why.replace(/\.$/, '')}.`, again = text('button', 'Try again'), read = text('button', 'Read about the waterfall');
  again.onclick = load;
  read.onclick = () => { close(); openHelp('reading-the-waterfall.md'); };
  stage.replaceChildren(text('p', words), again, read);
  say(words);
  again.focus();
}
