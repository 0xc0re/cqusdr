// What the station keeps: finished pictures for everyone, recordings for its owner alone.
import { onNews } from './words.js';
import { openPictures, picturesHere } from './pictures.js';
import { isOwner, station } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { el, mhz, text, toast } from './util.js';
import type { GalleryAnswer, GalleryItem, GalleryRoom } from './protocol-types.js';

const NAMES: Record<string, string> = { sstv: 'SSTV', fax: 'Weather fax', meteor: 'Meteor', elektro: 'Elektro' }, LOOK_AGAIN = 20_000;
const win = side('gallery', 'Gallery', 80, 460, 440, () => { shutSide(win); clearInterval(looking); list.replaceChildren(); });
const top = el('div', 'ask'), band = el('select'), kind = el('select'), now = text('button', 'Arriving now'), list = el('div', 'shots'), foot = text('p', '', 'full');
let items: GalleryItem[] = [], more = false, room: GalleryRoom | null = null, looking = 0, asked = 0;
band.setAttribute('aria-label', 'Band');
kind.setAttribute('aria-label', 'What to show');
kind.append(...[['', 'Everything'] as const, ['picture', 'Pictures'] as const, ['recording', 'Recordings'] as const].map(([value, name]) => Object.assign(text('option', name), { value })));
now.title = 'Pictures your own receivers are drawing';
now.onclick = openPictures;
band.onchange = kind.onchange = () => load();
top.append(band, kind, now);
win.body.append(top, list, foot);
onNews(() => { if (win.on) refresh(); });
win.news = () => refresh();

/** For forget.ts: recordings are for the owner alone. What they may see now comes again, or when Help gives the window back. */
export function forgetGallery(): void {
  asked++; // what is on its way was for somebody else
  for (const a of list.querySelectorAll('audio')) { a.pause(); a.removeAttribute('src'); a.load(); }
  [items, more, room] = [[], false, null];
  list.replaceChildren();
  foot.hidden = true;
  foot.textContent = '';
  kind.value = '';
  kind.hidden = !isOwner();
  if (win.on) load();
}
export function toggleGallery(): void { if (win.on) win.close(); else openGallery(); }
export function openGallery(): void {
  if (win.on) return openSide(win);
  const was = band.value;
  band.replaceChildren(...[{ id: '', name: 'All bands' }, ...station.bands].map((b) => Object.assign(text('option', b.name), { value: b.id })));
  band.value = station.bands.some((b) => b.id === was) ? was : '';
  kind.hidden = !isOwner();
  if (!isOwner()) kind.value = '';
  items = [];
  openSide(win);
  load();
  looking = setInterval(refresh, LOOK_AGAIN);
}

/** Null if it didn't come, and `overtaken` if something else was asked for meanwhile, or the window closed. */
async function fetchItems(before?: number): Promise<GalleryAnswer | 'overtaken' | null> {
  const b = station.bands.find((q) => q.id === band.value), wanted = new URLSearchParams(b ? { low: String(b.lo * 1000), high: String(b.hi * 1000) } : undefined);
  // Seen as a visitor, the owner's page shows what visitors get.
  const only = isOwner() ? kind.value : 'picture';
  if (only) wanted.set('kind', only);
  if (before) wanted.set('before', String(before));
  const mine = ++asked;
  try {
    const reply = await fetch(`/api/gallery?${wanted}`), got = reply.ok ? await reply.json() as GalleryAnswer : null; // the types are made from the server's own
    return mine === asked && win.on ? got : 'overtaken';
  } catch { return mine === asked ? null : 'overtaken'; }
}
async function load(before?: number): Promise<void> {
  const got = await fetchItems(before);
  if (got === 'overtaken' || !win.on) return;
  if (!got) {
    if (!items.length) list.replaceChildren(text('p', 'The gallery can\'t be reached right now.'));
    else if (before) { toast('The gallery can\'t be reached right now.'); draw(); }
    return;
  }
  items = before ? [...items, ...got.items] : got.items;
  ({ more, room } = got);
  draw();
}
/** Look for something new, but leave alone what is being listened to or looked at further down. */
function refresh(): void {
  now.hidden = !picturesHere();
  if (list.scrollTop < 40 && !list.querySelector('audio') && !list.contains(document.activeElement)) load();
}

const length = (s: number): string => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, '0')}`;
const day = (ms: SignalMs): string => new Date(ms).toISOString().slice(0, 16).replace('T', ' ');
function draw(): void {
  now.hidden = !picturesHere();
  list.replaceChildren(...items.map((i) => i.kind === 'recording' ? recording(i) : picture(i)));
  if (!items.length) list.append(text('p', isOwner() ? 'Nothing here yet. Switch on “Always decode” for pictures, or a recorder on a band\'s page, in the settings.' : 'Nothing here yet. Pictures that are sent on the air gather here.'));
  if (more) {
    const b = text('button', 'Show more');
    b.onclick = () => { b.disabled = true; load(items.at(-1)?.id); };
    list.append(b);
  }
  foot.hidden = !room || !isOwner();
  if (room) foot.textContent = `${room.used < 1e7 ? 'Less than 0.01' : (room.used / 1e9).toFixed(2)} of ${+(room.limit / 1e9).toFixed(2)} GB used. ${room.days ? `Everything goes after ${room.days === 1 ? 'a day' : `${room.days} days`}, and the oldest sooner` : 'The oldest go'} when it is full.`;
}
function caption(i: GalleryItem, name: string, ending: 'png' | 'wav', ...first: HTMLElement[]): HTMLElement {
  const words = el('figcaption'), hold = el('span', 'does'), save = text('a', 'Save');
  save.href = `/api/gallery/${i.id}`;
  save.download = `${name} ${mhz(i.freq_hz / 1000)} ${day(i.at_ms).replace(':', '')} UTC.${ending}`;
  hold.append(...first, save);
  if (isOwner()) {
    const away = text('button', 'Remove');
    away.onclick = () => remove(i, away);
    hold.append(away);
  }
  words.append(text('span', `${day(i.at_ms)}  ${mhz(i.freq_hz / 1000)}  ${name}${ending === 'wav' ? `  ${length(i.seconds)}` : ''}`), hold);
  for (const e of hold.children) e.setAttribute('aria-label', `${e.textContent} ${name}, ${day(i.at_ms)}`);
  return words;
}
function picture(i: GalleryItem): HTMLElement {
  const one = el('figure'), link = el('a'), image = el('img'), name = NAMES[i.decoder] ?? i.decoder;
  Object.assign(image, { loading: 'lazy', src: `/api/gallery/${i.id}`, alt: `${name} received on ${mhz(i.freq_hz / 1000)}, ${day(i.at_ms)}`, width: i.width, height: i.height });
  Object.assign(link, { href: image.src, target: '_blank', rel: 'noopener', title: 'Open in full size' });
  link.append(image);
  one.append(link, caption(i, name, 'png'));
  return one;
}
function recording(i: GalleryItem): HTMLElement {
  const one = el('figure', 'heard'), play = text('button', 'Listen');
  play.onclick = () => {
    // One at a time, or nobody could follow either.
    for (const a of list.querySelectorAll('audio')) { a.pause(); a.remove(); }
    const sound = el('audio');
    Object.assign(sound, { controls: true, autoplay: true, src: `/api/gallery/${i.id}` });
    sound.setAttribute('aria-label', 'Recording');
    sound.onerror = () => { if (!sound.isConnected) return; sound.remove(); toast('This recording can\'t be played. It may have made room for newer ones.'); };
    one.append(sound);
  };
  one.append(caption(i, i.mode?.toUpperCase() ?? 'Voice', 'wav', play));
  return one;
}
async function remove(i: GalleryItem, button: HTMLButtonElement): Promise<void> {
  const name = button.getAttribute('aria-label') ?? 'Remove', sure = 'Remove for good?';
  if (button.textContent !== sure) {
    button.textContent = sure;
    button.setAttribute('aria-label', `${sure} Press again`);
    button.onblur = () => { button.textContent = 'Remove'; button.setAttribute('aria-label', name); };
    return;
  }
  try {
    const reply = await fetch('/api/gallery', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ remove: [i.id] }) });
    if (!reply.ok) return toast(await reply.text() || 'That did not work. Try again.');
  } catch { return toast('The station can\'t be reached right now.'); }
  items = items.filter((q) => q !== i);
  draw();
}
