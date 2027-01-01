// Who else may do something here, how long visitors stay and who is kept out: pages of the settings, for the owner.
import { act, ask, choose, differing, draftField, flip, isSearching, kept, labeled, lead, leavePage, note, openPage, part, pick, presently, redraw, row, setFields, tell, way } from './settings-kit.js';
import { RIGHTS, listRights } from './state.js';
import { el, keysOf, tap, text, toast } from './util.js';
import type { Deed, DeedsAnswer, DoorAnswer, DoorRules, DoorWhich, MadeKey, PeopleChange, Person, Rank, Right } from './protocol-types.js';
import type { Fields } from './settings-kit.js';

const RANKS: Partial<Record<Rank, string>> = { helper: 'Helper', owner: 'Owner' };
/** Seconds, and what they are called. */
type Times = [seconds: number, name: string][];
const TIMES: Times = [[0, 'As long as they like'], [1800, '30 minutes'], [3600, 'One hour'], [7200, '2 hours'], [10800, '3 hours'], [21600, '6 hours']];
const PAUSES: Times = [[300, '5 minutes'], [900, '15 minutes'], [1800, '30 minutes'], [3600, 'One hour'], [21600, '6 hours']];
const QUIET: Times = [[0, 'For ever'], [1800, '30 minutes'], [3600, 'One hour'], [7200, '2 hours'], [14400, '4 hours']];
const WHICH: Record<DoorWhich, string> = { everyone: 'All countries', except: 'All but those I choose', only: 'Only those I choose' };

const names = new Intl.DisplayNames(['en'], { type: 'region' });
export function countryName(code: string): string { try { return names.of(code) ?? code; } catch { return code; } }

// ---------- owners and helpers ----------
let team: Person[] | null = null, deeds: DeedsAnswer | null = null, many = 0, made: MadeKey & { shown?: boolean } | null = null, changes = 0, person = 0; // `person` grows when what is on its way is for nobody any more
export const peopleNow = (): Person[] | null => team;
/** A pass-phrase that was shown isn't shown again. */
export const forgetKey = (): void => { if (made?.shown) made = null; };
/** Somebody else could be reading now. */
export function forgetPeople(): void { team = deeds = made = naming = null; many = 0; person++; }
export async function loadPeople(): Promise<void> {
  const mine = person, before = changes, all = await ask('GET', '/api/people');
  if (all.failed == null && before === changes && mine === person) { team = all.people; redraw(); }
}
type Undo = (() => void) | null | undefined;
/** `undo` makes what takes it back, of the people before and after it. */
const change = async (body: PeopleChange, words: string, undo?: (before: Person[], now: Person[]) => Undo): Promise<boolean> => {
  const mine = person, before = team, now = await ask('POST', '/api/people', body);
  if (mine !== person || now.failed != null) return false;
  changes++;
  team = now.people;
  made = now.made ?? made;
  tell(words, before && undo?.(before, now.people));
  redraw();
  return true;
};
let naming: HTMLElement | null = null; // the form for someone new, which stays while the page is drawn anew
export function peoplePage(): HTMLElement[] {
  if (!team) return [text('p', 'One moment…', 'why')];
  const out: HTMLElement[] = [lead('A helper can change the band without a vote, remove chat messages, edit the bookmarks for everyone, and end and block connections. Click a helper to switch any of these off. An owner can do all that you can.')];
  if (made) {
    const { key } = made;
    if (!isSearching()) made.shown = true;
    out.push(note(`The pass-phrase of ${made.name}`, text('p', made.key, 'key'), 'It is shown only now. Give it to them in a safe way, together with their name.',
      act('Copy', async () => { try { await navigator.clipboard.writeText(key); toast('Copied.'); } catch { toast('Select it and copy it by hand.'); } })));
  }
  for (const p of team) out.push(way(p.name, `${p.here ? 'Signed in now' : `Since ${new Date(p.since_ms).toLocaleDateString()}`}${p.rank === 'helper' && missing(p).length ? `, ${ALL - missing(p).length} of ${ALL} rights` : ''}`, RANKS[p.rank], () => openPage('person', p.id)));
  if (deeds && (deeds.deeds.length || team.some((p) => p.rank === 'helper'))) {
    const [last] = deeds.deeds;
    out.push(way('What helpers did', last ? `Last: ${deedOf(last)}. ${last.who}, ${when(last.at_ms)}` : `Nothing in the last ${deeds.days} days`, '', () => openPage('deeds')));
  }
  naming = naming?.isConnected ? naming : newcomer();
  return [...out, ...part('Add someone'), naming];
}
function newcomer(): HTMLDivElement {
  const box = el('div'), name = labeled(draftField({ maxLength: 30 }), 'Name'), key = labeled(draftField({ type: 'password', placeholder: 'Made up for them', maxLength: 128, autocomplete: 'new-password' }), 'Pass-phrase'), rank = labeled(pick(Object.entries(RANKS), 'helper', () => {}), 'What they may do');
  rank.dataset.draft = '';
  const add = async () => {
    const who = name.value.trim();
    if (!who) { toast('Say who it is first.'); return name.focus(); }
    const back = (before: Person[], now: Person[]): Undo => { const one = now.find((p) => !before.some((o) => o.id === p.id)); return one && (() => change({ do: 'remove', id: one.id }, 'As it was.')); };
    if (await change({ do: 'add', name: who, rank: rankOf(rank.value), key: key.value || null }, `${who} can sign in now.`, back)) { naming = null; redraw(); }
  };
  for (const i of [name, key]) i.onkeydown = (e) => { if (e.key === 'Enter') add(); };
  box.append(row('Name', '', name), row('Pass-phrase', 'At least 12 letters, or empty to get one to give them', key), row('What they may do', '', rank), row('', '', act('Add', add)));
  return box;
}
const ALL = Object.keys(RIGHTS).length, missing = (p: Person): Right[] => p.without ?? [];
/** Of what was chosen, which is one of RANKS. */
const rankOf = (v: string): Rank => v === 'owner' ? 'owner' : 'helper';
/** What a helper may do: in words, and a switch for each. */
const SWITCHES: Record<Right, [name: string, why: string]> = { band: ['Change the band without a vote', 'When off, the others on that radio are asked, as for a visitor'], chat: ['Remove chat messages', ''], bookmarks: ['Edit the bookmarks for everyone', 'Add, change, remove and import them'], listeners: ['End and block connections', 'And see who listens, with the beginning of each address'] };
function rightsOf(p: Person): HTMLElement[] {
  const may = (r: Right): boolean => !missing(p).includes(r), all = listRights(may);
  const set = (right: Right, may: boolean) => change({ do: 'set_right', id: p.id, right, may }, `${p.name} may ${may ? 'now' : 'no longer'} ${RIGHTS[right]}.`, () => () => change({ do: 'set_right', id: p.id, right, may: !may }, 'As it was.'));
  return [lead(`${p.name} ${all ? `may: ${all}` : 'has no rights beyond those of visitors'}. A change counts at once, and they stay signed in.`),
    ...keysOf(SWITCHES).map((r) => { const [name, why] = SWITCHES[r]; return row(name, why, flip(may(r), (v) => set(r, v))); })];
}

const MANY = 100; // deeds shown at first, and with each press of the button
const when = (ms: number): string => new Date(ms).toLocaleString([], { weekday: 'short', day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
const deedOf = (d: Deed): string => d.times > 1 ? `${d.what}, ${d.times.toLocaleString()} times` : d.what;
export async function loadDeeds(): Promise<void> {
  const mine = person, now = await ask('GET', '/api/deeds');
  if (now.failed == null && mine === person && JSON.stringify(now) !== JSON.stringify(deeds)) { deeds = now; redraw(); }
}
export function deedsPage(): HTMLElement[] {
  if (!deeds) return [text('p', 'One moment…', 'why')];
  const { deeds: all, days, most } = deeds, shown = Math.max(many, MANY);
  const out = [lead(`What helpers did with their rights in the last ${days} days, ${most.toLocaleString()} entries at most. What somebody repeats within 5 minutes is one entry. The text of a removed message isn't kept.`)];
  if (!all.length) out.push(text('p', 'Nothing yet.', 'why'));
  for (const d of all.slice(0, shown)) out.push(row(deedOf(d), `${d.who}, ${d.times > 1 ? 'last ' : ''}${when(d.at_ms)}`));
  if (all.length > shown) out.push(row(`${(all.length - shown).toLocaleString()} more`, '', act('Show more', () => { many = shown + MANY; redraw(); })));
  return out;
}
export function personPage(id: number): HTMLElement[] | null {
  const p = team?.find((o) => o.id === id);
  if (!p) return team ? null : [text('p', 'One moment…', 'why')];
  return [...(p.rank === 'helper' ? rightsOf(p) : [lead(`${p.name} is an owner and can do all that you can, except save a copy of the settings.`)]),
    row('Helper or owner', 'They have to sign in again after a change.', pick(Object.entries(RANKS), p.rank, (v) => {
    change({ do: 'set_rank', id, rank: rankOf(v) }, `${p.name} is ${v === 'owner' ? 'an owner' : 'a helper'} now.`, () => () => change({ do: 'set_rank', id, rank: p.rank }, 'As it was.'));
  })),
    row('Pass-phrase', 'The old one stops working at once.', act('Make a new one', () => { leavePage(); presently(`Making a new pass-phrase for ${p.name}.`, () => change({ do: 'new_key', id, key: null }, `${p.name} has a new pass-phrase. It is under “Owners and helpers”.`), true); })),
    row('Remove them', 'They are signed out and can\'t come back.', act('Remove', () => { leavePage(); presently(`Removing ${p.name}.`, () => change({ do: 'remove', id }, `${p.name} can no longer sign in.`)); }))];
}

// ---------- the door ----------
const door = kept({ load: () => ask('GET', '/api/door'), part: (reply): Partial<DoorRules> => reply?.rules ?? {}, send: (from, to) => ask('PATCH', '/api/door', differing(from, to)) });
export const loadDoor = door.refresh;
export const doorNow = (): DoorAnswer | null => door.reply && { ...door.reply, rules: { ...door.reply.rules, ...door.now } };
const setDoor = (rules: Fields<Partial<DoorRules>>, words: string): Promise<boolean> => setFields(door, rules, words);
const plus = (one: string) => (all: string[]): string[] => all.includes(one) ? all : [...all, one].sort(), minus = (one: string) => (all: string[]): string[] => all.filter((o) => o !== one);
/** A number that isn't on the list was written into the file by hand. It stays until another is chosen. */
const long = (options: Times, value: number, set: (seconds: number) => void): HTMLSelectElement => pick(options.some(([v]) => v === value) ? options : [...options, [value, `${Math.round(value / 60)} minutes`]], value, (v) => set(+v));
const called = (options: Times, v: number): string => options.find(([o]) => o === v)?.[1].toLowerCase() ?? '';

export function stayPage(): HTMLElement[] {
  const now = doorNow();
  if (!now) return [text('p', 'One moment…', 'why')];
  const { rules } = now;
  return [lead('Those who sign in stay as long as they like.'),
    row('Listening in one go', 'They are told five minutes before it ends.', long(TIMES, rules.listen_s, (v) => setDoor({ listen_s: v }, `In one go: ${called(TIMES, v)}`))),
    ...(rules.listen_s ? [row('Then a pause of', 'Before they can come back. Someone else who shares their address may have to wait too.', long(PAUSES, rules.pause_s, (v) => setDoor({ pause_s: v }, `Then a pause of ${called(PAUSES, v)}`)))] : []),
    row('A page nobody touches stays connected', tap('It asks two minutes before the end. One click brings the page back.'), long(QUIET, rules.idle_s, (v) => setDoor({ idle_s: v }, `A page nobody touches stays connected: ${called(QUIET, v)}`)))];
}
async function takeCountries(file: File): Promise<void> {
  if (file.size > 16 * 2 ** 20) return toast('That file is too big to be the list.');
  const now = await ask('POST', '/api/door/countries', file);
  if (now.failed == null) { door.take(now); redraw(); tell('The list is in use.'); }
}
export function doorPage(): HTMLElement[] {
  const now = doorNow();
  if (!now) return [text('p', 'One moment…', 'why')];
  const { rules, list, you } = now, chosen = rules.countries, day = String(list?.day ?? '').replace(/^(\d{4})(\d\d)(\d\d)$/, '$1-$2-$3');
  const out = [row('Turn programs away', 'Browsers, screen readers and your own network always come in.', flip(rules.robots, (v) => setDoor({ robots: v }, `Turn programs away: ${v ? 'on' : 'off'}`))),
    ...part('Countries', 'By where an address is registered, which is not always where someone is. You and your own network always come in.'),
    row('The list of addresses', list ? `From ${day}, with ${list.codes.length} countries. Addresses move, so renew it now and then.` : 'None yet, so all countries are let in. Run tools/countries.py on your computer and choose the file it makes.', ...choose('Choose a file', '.bin', takeCountries, 'List of addresses'))];
  if (!list && rules.which === 'everyone') return out;
  const more = (list?.codes ?? []).filter((c) => !chosen.includes(c)).map((c): [string, string] => [c, countryName(c)]).sort((a, b) => a[1].localeCompare(b[1]));
  const who = you.near ? 'You are on the station\'s own network now.' : `You come from ${you.country ? countryName(you.country) : 'a place the list doesn\'t know'} now.`;
  out.push(row('Let in', `${rules.which === 'only' ? 'Addresses that aren\'t on the list are kept out too. ' : ''}${who}`, pick(Object.entries(WHICH), rules.which, (typed) => {
    const v = keysOf(WHICH).find((one) => one === typed);
    if (!v) return;
    if (v === 'only' && !chosen.length) { toast('Choose the countries to let in first.'); return redraw(); }
    setDoor({ which: v }, `Let in: ${WHICH[v].toLowerCase()}`);
  })));
  if (more.length) out.push(row('Choose a country', rules.which === 'only' ? 'It is let in.' : rules.which === 'except' ? 'It is kept out.' : 'Nothing changes until you say above what the choice means.', pick([['', 'Choose'], ...more], '', (c) => c && setDoor({ countries: plus(c) }, `${countryName(c)} is chosen.`))));
  for (const c of chosen) out.push(row(countryName(c), rules.which === 'only' ? 'Let in' : rules.which === 'except' ? 'Kept out' : 'Chosen', labeled(act('Remove', () => setDoor({ countries: minus(c) }, `${countryName(c)} is off the list.`), rules.which === 'only' && chosen.length === 1), `Remove ${countryName(c)}`)));
  if (rules.which === 'everyone') return out;
  for (const n of rules.always) out.push(row(n, n === you.network ? 'Always let in. You are there now.' : 'Always let in', labeled(act('Remove', () => setDoor({ always: minus(n) }, `${n} is off the list.`)), `Remove ${n}`)));
  if (!you.near && !rules.always.includes(you.network)) out.push(row('The network you are on now', 'Always let in whoever is there, wherever the list says it is', act('Let it in', () => setDoor({ always: plus(you.network) }, `${you.network} is always let in.`))));
  return out;
}
