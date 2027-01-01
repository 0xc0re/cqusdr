// What is kept, for how long, and forgetting it: a page of the settings, for the owner.
import { forgetCaptions } from './captions.js';
import { forgetDay } from './day.js';
import { forgetHeard } from './heard.js';
import { size, lasted } from './overview.js';
import { act, ask, kept, labeled, lead, once, openPage, part, pick, presently, redraw, row, tell, way } from './settings-kit.js';
import { station } from './state.js';
import { forgetTalk } from './talk.js';
import { el, keysOf, text, toast } from './util.js';
import { redraw as redrawBand } from './view.js';
import { forgetWords } from './words.js';
import { forgetPlaces } from './world.js';
import type { KeptAnswer, KeptItem, KeptKind } from './protocol-types.js';

/** For how long each kind is kept, by the names of the server's choices. */
type Keeps = Partial<Record<KeptKind, string>>;

const PATH = '/api/kept';
/** The names, in the order they are shown, and what is said about how much there is. */
const KINDS: Record<KeptKind, [name: string, why: (k: KeptItem) => string]> = {
  history: ['Time machine', (k) => k.reaches_s ? `Reaches back ${lasted(k.reaches_s)}${station.band ? ` on ${station.band.name}` : ''}` : 'To go back in time on every band'],
  messages: ['Messages', (k) => `FT8, Morse, APRS and the rest${count(k)}`],
  heard: ['Who was heard', (k) => `Call sign, time, band and place, never what was said${count(k)}`],
  pictures: ['Pictures and charts', (k) => `In the gallery${count(k)}`],
  recordings: ['Recordings', (k) => `Only for you${count(k)}`],
};
const count = ({ items, bytes }: KeptItem) => items == null ? '' : `: ${items ? items.toLocaleString() : 'none'} now${items && bytes ? `, ${size(bytes)}` : ''}`;
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);
const choices = (reply: KeptAnswer | null): Keeps => Object.fromEntries((reply?.kinds ?? []).map((k) => [k.id, k.keep]));
const shelf = kept({
  load: () => ask('GET', PATH), part: choices,
  send: (from, to) => { const id = keysOf(to).find((k) => !same(from[k], to[k]))!; return ask('PUT', PATH, { id, was: from[id]!, now: to[id]! }); }, // it is only called where one differs, and both are made of the same answer
  after: (from, to) => { if (from.heard !== to.heard) forgetDay(); },
});
export const loadKept = shelf.refresh;
const kinds = () => (shelf.reply?.kinds ?? []).filter((k) => KINDS[k.id]);

export function keptPage(): HTMLElement[] {
  if (!shelf.reply) return [text('p', 'One moment…', 'why')];
  const now = shelf.now, out = [lead('Everything goes by itself when its time is up or its space is full. What is older than you choose here goes at once.')];
  for (const id of keysOf(KINDS)) {
    const k = kinds().find((o) => o.id === id), [name, why] = KINDS[id];
    if (!k) continue;
    const one = now[id] ?? k.keep, called = (v: string) => k.choices.find((c) => c.value === v)?.name ?? v, all = k.choices.some((c) => c.value === one) ? k.choices : [...k.choices, { value: one, name: one }];
    out.push(row(name, `${why(k)}${k.restart ? '. A change counts after a restart.' : ''}`, pick(all.map((c) => [c.value, c.name]), one, (v) => shelf.change((o) => ({ ...o, [id]: v }), `${name}: ${called(v).toLowerCase()}`, { touches: (o) => o[id], back: (was) => (o) => ({ ...o, [id]: was[id] }) }))));
  }
  const back = text('p', 'Pictures, recordings and who was heard are not in it. To bring it back, stop the server and run ', 'why');
  back.append(text('code', 'cqusdr --restore FILE'), '.');
  const copy = row('Settings in one file', `To keep, or to move to another computer. ${SECRET}`, labeled(act('Save a copy', saveCopy), 'Save a copy of the settings'));
  copy.classList.add('many');
  return [...out, way('Clear now', 'Bookmarks and settings stay', '', () => openPage('clear')), ...part('Backup'), copy, back];
}
const SECRET = 'The station\'s keys and passwords are in it. Whoever has this file can sign in as the owner, so keep it private.';
const MAKING = 120_000; // milliseconds until it has to begin to come
/** Saves what the server sends as a file, like a link to it would, which couldn't say which page asks. */
const saveCopy = once(async () => {
  const given = new AbortController(), late = setTimeout(() => given.abort(), MAKING);
  toast('Making a copy…');
  try {
    const reply = await fetch('/api/backup', { method: 'POST', signal: given.signal });
    clearTimeout(late);
    if (!reply.ok) return toast(await reply.text() || 'That did not work. Try again.');
    const file = await reply.blob(), link = el('a'), left = Number(reply.headers.get('X-Left-Out'));
    link.href = URL.createObjectURL(file);
    link.download = reply.headers.get('Content-Disposition')?.match(/filename="([\w.-]+)"/)?.[1] ?? 'cqusdr-settings.tar';
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
    toast(left ? `Saved, but ${left === 1 ? 'one file is' : `${left} files are`} not in it. The server's log says which.` : 'Saved. Keep the file private: your keys are in it.');
  } catch { toast('The copy didn\'t come. Try again.'); } finally { clearTimeout(late); }
});
export function clearPage(): HTMLElement[] {
  if (!shelf.reply) return [text('p', 'One moment…', 'why')];
  const clear = (ids: KeptKind[], name: string) => presently(`Clearing ${name}.`, async () => {
    const reply = await ask('POST', PATH, { clear: ids });
    if (reply.failed != null) return;
    if (ids.includes('heard')) forgetDay();
    if (ids.includes('messages')) { forgetHeard(); forgetWords(); forgetPlaces(); forgetTalk(); forgetCaptions(); redrawBand(); }
    shelf.take(reply);
    tell('Cleared.');
    redraw();
  });
  const all = kinds(), button = (ids: KeptKind[], name: string, title: string) => labeled(act('Clear', () => clear(ids, name)), `Clear ${title}`);
  return [lead('What is cleared can\'t be brought back.'), ...keysOf(KINDS).flatMap((id) => { const k = all.find((o) => o.id === id), [name] = KINDS[id]; return k ? [row(name, k.items == null ? '' : `${k.items ? k.items.toLocaleString() : 'None'} now${k.items && k.bytes ? `, ${size(k.bytes)}` : ''}`, button([id], name.toLowerCase(), name))] : []; }),
    row('All of it', '', button(all.map((k) => k.id), 'all of it', 'all of it'))];
}
