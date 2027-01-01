// Who may do what here, and who is listening now: pages of the settings for the owner, and one for helpers.
import { countryName, doorNow, peopleNow } from './people.js';
import { options, optionsReply, setLimit, setOption, setStation, stationNow, stationReply } from './station-store.js';
import { act, ask, field, flip, labeled, lead, openPage, part, redraw, row, tell, way } from './settings-kit.js';
import { isOwner } from './state.js';
import { text, toast } from './util.js';
import type { DoorAnswer, ListenersAnswer, ListenersChange, MostAtOnce, OptionsAnswer } from './protocol-types.js';

let state: ListenersAnswer | null = null, person = 0; // `person` grows when what is on its way is for nobody any more
export async function loadListeners(): Promise<void> {
  const mine = person, now = await ask('GET', '/api/listeners');
  if (mine !== person || now.failed != null || JSON.stringify(now) === JSON.stringify(state)) return;
  state = now;
  redraw();
}
/** Tells whether there was anything. */
export const forgetListeners = (): boolean => { const had = !!state; state = null; person++; return had; };
/** How many visitors there are, as far as this page knows. */
export const visitors = (): number | undefined => state?.here.filter((p) => !p.owner).length;
const some = (n: number): string => n === 1 ? '1 visitor' : `${n || 'No'} visitors`;

export function listenersPage(): HTMLElement[] {
  if (!isOwner()) return nowPage();
  const s = stationNow(), o = options();
  if (!stationReply() || !optionsReply()) return [text('p', 'One moment…', 'why')];
  const { speech_given, captions }: Partial<OptionsAnswer> = optionsReply() ?? {}, team = peopleNow() ?? [], helpers = team.length, { rules }: Partial<DoorAnswer> = doorNow() ?? {}, limit = (key: keyof MostAtOnce, name: string, why: string, most: number): HTMLElement[] => o.limits ? [row(name, why, field(o.limits[key], (v): false | void => {
    if (!(Number.isInteger(v) && v >= 1 && v <= most)) { toast(`A number from 1 to ${most}.`); return false; }
    setLimit(key, v, `${name}: ${v}`);
  }, { numeric: true, className: 'short' }))] : [];
  return [
    row('Anyone can change the band', 'When off, visitors ask and the others vote', flip(s.open_bands, (v) => setStation({ open_bands: v }, `Anyone can change the band: ${v ? 'on' : 'off'}`))),
    row('Captions of amateurs for everyone', 'And of CB. Business and police always stay with you', flip(!s.keep_captions, (v) => setStation({ keep_captions: !v }, `Captions of amateurs for everyone: ${v ? 'on' : 'off'}`))),
    row('Chat', 'Listeners can write to each other', flip(o.chat, (v) => setOption('chat', v, `Chat: ${v ? 'on' : 'off'}`))),
    way('Captions and nets', !(speech_given ? captions : o.speech) ? 'Nothing is written down' : o.nets.length ? o.nets.map((n) => n.name).join(', ') : speech_given ? `What is said is written down at ${speech_given}` : 'What is said is written down on this computer', '', () => openPage('nets')),
    ...part('Listening now'), way(some(visitors() ?? 0), state?.blocked.length ? `${state.blocked.length} blocked` : 'Where they are and how long they are here', '', () => openPage('now')),
    ...part('Who helps you'), way('Owners and helpers', helpers ? `You and ${team.map((p) => p.name).join(', ')}` : 'Only you', '', () => openPage('people')),
    ...part('Limits'), ...limit('listeners', 'Listeners at once', '', 1000), ...limit('receivers', 'Receivers for each', '', 16),
    way('How long visitors stay', rules?.listen_s ? 'They get a turn' : 'As long as they like', '', () => openPage('stay')),
    way('Robots and countries', !rules ? '' : `${rules.robots ? 'Programs are turned away' : 'Programs are let in'}${rules.which === 'everyone' ? '' : rules.which === 'only' ? `, only ${rules.countries.map(countryName).join(', ')}` : `, not ${rules.countries.map(countryName).join(', ')}`}`, '', () => openPage('door'))];
}

const since = (ms: number): string => { const min = Math.max(0, Math.round((Date.now() - ms) / 60_000)); return min < 1 ? 'just now' : min < 60 ? `${min} min` : `${Math.floor(min / 60)} h ${min % 60} min`; };
const until = (ms: number | null): string => ms == null ? 'for good' : `until ${new Date(ms).toLocaleString([], { weekday: 'short', hour: '2-digit', minute: '2-digit' })}`;
/** What takes it back, of who was here and blocked before and after it. */
type Undo = (before: ListenersAnswer, now: ListenersAnswer) => ListenersChange | null;
const change = async (body: ListenersChange, words: string, undo?: Undo | null): Promise<void> => {
  const mine = person, now = await ask('POST', '/api/listeners', body);
  if (mine !== person || now.failed != null) return;
  const before = state;
  state = now;
  redraw();
  const back = before && undo?.(before, now);
  tell(words, back && (() => change(back, 'Let in again.')));
};
/** Whom this block added, to be let in again. */
const added: Undo = (before, now) => {
  const one = now.blocked.find(([network]) => !before.blocked.some(([other]) => other === network));
  if (!one) return null;
  return isOwner() ? { do: 'allow', network: one[0] } : one[1].id ? { do: 'let_in', id: one[1].id } : null;
};
export function nowPage(): HTMLElement[] {
  if (!state) return [text('p', 'One moment…', 'why')];
  const { here, blocked } = state, out: HTMLElement[] = [lead(`${some(here.filter((p) => !p.owner).length)} now. ${isOwner() ? 'Addresses are shown to you only, and kept only for those you block.' : 'You see only the beginning of each address.'}`)];
  for (const p of here) {
    const from = p.country ? `${p.address}, ${countryName(p.country)}` : p.address, away = (name: string, hours: number | null, words: string) => labeled(act(name, () => change({ do: 'send_away', id: p.id, ...(hours != null && { hours }) }, words, hours == null ? null : added)), `${name}: ${from}`);
    out.push(p.owner ? row(from, `${p.name ?? (isOwner() ? 'You' : 'The owner')}, ${since(p.since_ms)}`) : row(from, `Here for ${since(p.since_ms)}`,
      away('End', null, 'The connection is ended.'), away('Block for a day', 24, 'Blocked for a day.'), away('Block', 0, 'Blocked for good.')));
  }
  if (blocked.length) out.push(...part('Blocked'));
  for (const [network, { until_ms, by, id }] of blocked) {
    out.push(row(network, `Kept out ${until(until_ms)}, with everyone from the same home. ${by ? `By ${by}.` : isOwner() ? '' : 'By the owner.'}`, ...(isOwner() || id ? [labeled(act('Let in again', () => change(isOwner() ? { do: 'allow', network } : { do: 'let_in', id: id ?? '' }, 'Let in again.')), `Let in again: ${network}`)] : [])));
  }
  return out;
}
