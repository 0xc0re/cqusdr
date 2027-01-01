// The settings page with the owner's list of receivers to listen from, and of addresses never to use.
// They are /api/elsewhere and /api/elsewhere/never, which web.rs and never.rs in
// crates/server/src/elsewhere describe.
import { aboutPlaces, allPlaces, changePlaces, neverUsed, siteOf } from './elsewhere.js';
import { sharing } from './elsewhere-visitors.js';
import { act, ask, draftField, flip, kept, labeled, lead, note, once, part, pick, redraw, row } from './settings-kit.js';
import { likewise } from './together.js';
import { el, text, toast } from './util.js';
import type { Site } from './elsewhere.js';
import type { ElsewherePlace, ReceiverKind } from './protocol-types.js';
import type { Change } from './settings-kit.js';

const USUAL_PORT = 8073, LONGEST_NAME = 40, AGAIN = 5000; // the last in milliseconds
const KINDS: [id: ReceiverKind, name: string][] = [['openwebrx', 'OpenWebRX'], ['kiwisdr', 'KiwiSDR']];
const written = ({ host, port, secure }: Site): string => `${secure ? 'https://' : ''}${host.includes(':') ? `[${host}]` : host}${secure && port === 443 ? '' : `:${port}`}`;
const never = kept({
  load: () => ask('GET', '/api/elsewhere/never'),
  part: (reply) => reply?.hosts ?? [],
  send: (from, to, reply) => ask('PUT', '/api/elsewhere/never', { revision: reply.revision, hosts: to }),
  after: (from, to) => neverUsed(to),
});
let askedAt: ClockMs = -Infinity, kind: ReceiverKind = 'openwebrx'; // what is chosen stays when the page is drawn anew
/** Of an address as people copy it from their browser. The server decides whether it will do. */
function addressOf(typed: string): Omit<Site, 'kind'> {
  const [, scheme = '', place = ''] = /^(?:([a-z]+):\/\/)?([^/?#]*)/i.exec(typed.trim()) ?? [];
  const secure = /^(https|wss)$/i.test(scheme);
  const [, host = place, port] = /^(\[.*\]|[^:]*)(?::(\d{1,5}))?$/.exec(place) ?? [];
  return { host: host.replace(/^\[|\]$/g, ''), port: port ? +port : secure ? 443 : scheme ? 80 : USUAL_PORT, ...(secure && { secure }) };
}
/** Undo leaves alone what somebody else changed meanwhile. */
const change = (words: string, edit: Change<ElsewherePlace[]>): Promise<boolean> => changePlaces(edit, words, { back: (was, now) => (all) => likewise(now, was, all) });

export function elsewherePage(): HTMLElement[] {
  const about = aboutPlaces();
  if (!about) return [text('p', 'One moment…', 'why')];
  const all = allPlaces(), most = about.most ?? 20, together = about.most_at_once ?? 1;
  const out: HTMLElement[] = [lead('Hear a voice from other people\'s antennas as well as from yours: beside each other, the clearest, or all in one. Choose it under “All controls” of a receiver on USB, LSB, AM or SAM.'),
    note('You are a guest there', 'It takes a place on somebody else\'s receiver for as long as you listen. If its page has rules, follow them, and turn it off when you are done. They see this station\'s address on the internet and what you tune to.')];
  if (!about.there) out.push(note('Not now', 'This station can\'t connect to others while it plays a recording.'));
  out.push(...forVisitors());
  out.push(...part('Receivers', all.length > together ? `One receiver of yours can be heard from ${together} of them at once. It begins with those that can hear your frequency, in this order.` : ''));
  const { open, shared } = sharing.now;
  for (const p of all) out.push(row(p.name, `${KINDS.find(([id]) => id === p.kind)?.[1] ?? p.kind}, ${written(p)}`, labeled(act('Remove', () => change(`${p.name} is removed.`, (list) => list.filter((o) => siteOf(o) !== siteOf(p)))), `Remove ${p.name}`), ...(open && p.id ? [labeled(act(shared.includes(p.id) ? 'Shared' : 'Only you', () => share(p, !shared.includes(p.id))), `${p.name}: ${shared.includes(p.id) ? 'shared with visitors' : 'only for you'}. Change it`)] : [])));
  if (!all.length) out.push(text('p', 'None yet.', 'why'));
  out.push(...part('Add a receiver'), all.length >= most ? text('p', `There is room for ${most}. Remove one first.`, 'why') : form(), ...neverUse());
  return out;
}
const share = (p: ElsewherePlace, on: boolean): Promise<boolean> => sharing.change(({ open, shared }) => ({ open, shared: on ? [...new Set([...shared, p.id])] : shared.filter((id) => id !== p.id) }), on ? `Visitors can hear ${p.name}.` : `${p.name} is only for you.`, { back: () => (now) => ({ ...now, shared: on ? now.shared.filter((id) => id !== p.id) : [...now.shared, p.id] }) });
function forVisitors(): HTMLElement[] {
  const out = part('Visitors');
  if (!sharing.reply) { sharing.refresh(); return [...out, text('p', 'One moment…', 'why')]; }
  const { open } = sharing.now;
  out.push(row('Visitors may listen from elsewhere', 'To receivers on the map and to those you share below. One at a time, 3 visitors at once, 15 minutes until they are asked. One connection stays yours.', labeled(flip(open, (on) => sharing.change((now) => ({ ...now, open: on }), on ? 'Visitors may listen from elsewhere now.' : 'Only you can listen from elsewhere now.', { back: () => (now) => ({ ...now, open: !on }) })), 'Visitors may listen from elsewhere')));
  if (open) out.push(text('p', 'Visitors never see a receiver that says “Only you”, not even on the map.', 'why'));
  return out;
}
function form(): HTMLDivElement {
  const box = el('div'), name = labeled(draftField({ placeholder: 'The hill', maxLength: LONGEST_NAME }), 'Name'), address = labeled(draftField({ inputMode: 'url', placeholder: 'receiver.example:8073', maxLength: 300 }), 'Address');
  const add = once(async () => {
    const title = name.value.trim(), missing = [name, address].find((i) => !i.value.trim());
    if (missing) { missing.focus(); return toast(missing === name ? 'Give it a name first.' : 'Say where it is first.'); }
    const place = addressOf(address.value);
    if (await change(`${title} is added.`, (list) => [...list, { id: '', name: title, kind, ...place }])) { name.value = address.value = ''; kind = 'openwebrx'; redraw(); }
  });
  for (const i of [name, address]) i.onkeydown = (e) => { if (e.key === 'Enter') add(); };
  box.append(row('Name', 'What you call it', name), row('Kind', 'What it runs, as its page says', pick(KINDS, kind, (v) => { kind = KINDS.find(([id]) => id === v)?.[0] ?? kind; })), row('Address', 'As you open it in a browser', address), row('', '', act('Add it', add)));
  return box;
}
/** Addresses this station leaves alone, whatever a list says. */
function neverUse(): HTMLElement[] {
  const out = part('Never use', 'Addresses this station never connects to, for an owner who asked.');
  if (!never.reply) {
    if (performance.now() - askedAt > AGAIN) { askedAt = performance.now(); never.refresh(); }
    return [...out, text('p', 'The list isn\'t here yet.', 'why')];
  }
  const set = (words: string, edit: Change<string[]>) => never.change(edit, words, { back: (was, now) => (all) => likewise(now, was, all) });
  for (const host of never.now) out.push(row(host, '', labeled(act('Remove', () => set(`${host} may be used again.`, (all) => all.filter((h) => h !== host))), `Remove ${host}`)));
  const field = labeled(draftField({ inputMode: 'url', placeholder: 'receiver.example', maxLength: 300 }), 'Address never to use');
  const add = once(async () => {
    const { host } = addressOf(field.value);
    if (!host) { field.focus(); return toast('Say which address first.'); }
    if (await set(`${host} is never used now.`, (all) => all.includes(host) ? all : [...all, host])) field.value = '';
  });
  field.onkeydown = (e) => { if (e.key === 'Enter') add(); };
  const box = el('div'); // what is typed in it stays with its button when the page is drawn anew
  box.append(row('Address never to use', 'And every name below it', field), row('', '', act('Add it', add)));
  return [...out, box];
}
