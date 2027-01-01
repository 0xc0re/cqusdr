// Listening from elsewhere: the row in a receiver's window that chooses how to hear it from other
// places as well, the list of those places, and what the station says of them.
//
// It is for whoever has the feature "elsewhere", and speaks the message "elsewhere" of
// crates/proto/src/message.rs in both directions. Nothing of it is kept: a page that is loaded
// again never takes a place on somebody else's receiver by itself.
import { isOn, listen, soundOf, wantsSound } from './audio.js';
import { send } from './connection.js';
import { pass } from './modes.js';
import { ask, kept } from './settings-kit.js';
import { hasElsewhere, isOwner, station, store } from './state.js';
import { hideNotice, notice } from './stay.js';
import { $, canUndo, clamp, el, say, text, toast } from './util.js';
import type { ServerOf } from './connection.js';
import type { Listener } from './link.js';
import type { ElsewhereAbout, ElsewherePlace, PlaceNow, Play } from './protocol-types.js';
import type { Answer } from './settings-kit.js';

/** How a receiver is heard from other places: what was asked for and when, or 0 once that was answered, and the
 *  station's last word. */
export type Elsewhere = {
  wish: Wish, asked: ClockMs, now?: Told | undefined,
  /** When somebody said last that they are still there. */
  stayed?: ClockMs,
};
/** The places by their ids, and the one that is heard alone for now. */
export type Wish = { places: string[], play: Play, only: string | null };
type Told = ServerOf<'elsewhere'>;
/** All that this module keeps on a listener besides, and what it needs of the window that has one. */
export type FromElsewhere = {
  elsewhere?: Elsewhere | null,
  /** The search down the list, and the place of the map that is only tried so far. */
  hunt?: Hunt | null, trying?: Trying | null,
  /** The places and the way that were used last, for the next time. */
  places?: string[] | null | undefined, way?: Play,
  /** What was pressed, until it is asked for: another press meanwhile makes a new one. */
  choice?: { play: Play } | null,
  /** The place that came from the map. */
  pick?: string | null | undefined,
  /** When the places were left, and since when nothing is to be heard here, or 0. */
  leftAt?: ClockMs, silentSince?: ClockMs,
  /** Something of this is another one now. */
  onElsewhere?: () => void,

  /** The color of the window. */
  color?: string,
  /** Whether all controls are shown, and which of them. */
  more?: boolean, tab?: string,
  /** Whether the row was offered when it was drawn last. */
  offered?: boolean,
};
/** Whoever was chosen by name is in neither of the two: `open` are those the page chose that weren't heard yet, and
 *  `tried` all that were asked since the press. */
type Hunt = { open: Set<string>, tried: Set<string>, band: string | undefined, f: Khz, words: string, busy: boolean };
/** `old` is the one it takes the place of, and `since` when it began to line up, or 0. */
type Trying = { id: string, only: boolean, old: string | null, since: ClockMs };
/** A receiver with the row in its window. */
type Shown = Listener & { acts: { elsewhere: (play: Play | null) => void, addPlace: () => void } };
/** What tells one receiver of the world from another. */
export type Site = Pick<ElsewherePlace, 'kind' | 'host' | 'port' | 'secure'>;
/** A place as it is shown: before the station said anything of it, only its name and that it is being connected to. */
type Seen = Pick<PlaceNow, 'id' | 'name' | 'state'> & Partial<PlaceNow>;
/** One of the list, and how likely it hears the frequency. `can` is null if nobody knows. */
type Likely = { id: string, name: string, can: boolean | null, away: boolean, taken: boolean, rank: number, words: string, ago: number };
/** How it goes with a place of the map: see useOf(). */
export type Use = { l: Listener, id: string, wish: Wish, now: Seen | undefined, heard: string | null | undefined, since: ClockMs | undefined, old: string | null | undefined };

const OURS = 'ours';
const VOICES = ['USB', 'LSB', 'AM', 'SAM'];
const WAYS: [play: Play | null, name: string, why: string][] = [[null, 'Off', 'Only this station'], ['beside', 'Beside', 'Ours on the left, another place on the right'], ['best', 'Best', 'Whichever is clearest at the moment'], ['blend', 'Blend', 'All that are clear enough, made into one']];
/** In a few words, and in a sentence about the place. */
const STATES = new Map<string, string[]>(Object.entries({
  connecting: ['connecting'], lining_up: ['syncing'], ready: [''], waiting: ['waiting', 'can\'t be asked now'],
  other_band: ['on another band', 'is on another band'], busy: ['busy', 'is busy'], refused: ['refused', 'didn\'t let us in'], gone: ['gone', 'is gone'],
}));
const COMING = ['connecting', 'lining_up', 'ready', 'waiting']; // there is, or may soon be, something to hear
const SOUNDS = ['lining_up', 'ready'];
const FAILED = ['other_band', 'busy', 'refused', 'gone', 'waiting']; // before it was ever heard, that is
export const ONLY_OURS = 'Only what this station hears can be kept. Turn Elsewhere off first.';
const ANSWERS = 3000;   // milliseconds after which what the station says counts more than what was asked for
const FRESH = 60_000;   // how long the owner's list is good for, in milliseconds
const SILENT = 60_000;  // how long it may be silent here before the places are left. A short mute shouldn't cost the wait for coming back
const FULL = 30;        // dB that fill a place's line
const AGAIN = [1500, 3000]; // when to ask again while the station finds out which places hear what, in milliseconds
const LATELY = 7200;    // seconds for which the band a place was on when we left it says anything
const JUST = 600;       // and for which it is likely still there
const TRIES = 8;        // places that one press may ask. Each is a short visit at somebody's receiver
const FAR = 500;        // kHz; whoever tunes farther wants something else
const NEXT = '+';       // in the choice, where ids are
const NOBODY = 'No other place on your list is on this band now.';
const HEARD = .02;      // a smaller share is nothing anybody hears

// ---------- the owner's list ----------
let choosing = false; // whether the next question may make the station ask the places what they hear
type Dated = Answer<'GET', '/api/elsewhere'> & { at: ClockMs };
const dated = <R extends object>(reply: R): R & { at: ClockMs } => ({ ...reply, at: performance.now() });
const shelf = kept<Dated, ElsewherePlace[]>({
  load: async () => {
    const path = choosing ? '/api/elsewhere?choosing' : '/api/elsewhere';
    choosing = false;
    return dated(await ask('GET', path));
  },
  part: (reply) => reply?.places ?? [],
  send: async (from, to, reply) => dated(await ask('PUT', '/api/elsewhere', { revision: reply.revision, places: to })),
  after: () => listCame(),
});
let toldOfList: () => void = () => {}, askedAt: ClockMs = -Infinity, lookedAt: ClockMs = -Infinity;
/** `fn` is called when the list is another one. */
export function onPlaces(fn: () => void): void { toldOfList = fn; }
export async function loadPlaces(): Promise<boolean> { askedAt = performance.now(); const there = await shelf.refresh(); listCame(); return there; }
/** Somebody else could be reading now, and the list is asked for anew where it is shown. */
export function forgetAsked(): void { askedAt = -Infinity; }
export const allPlaces = (): ElsewherePlace[] => shelf.now;
/** Everything the server said about it, or null before it did. */
export const aboutPlaces = (): Dated | null => shelf.reply;
export const changePlaces = shelf.change;
export const mostAtOnce = (): number => shelf.reply?.most_at_once ?? 1;

// ---------- picked on the map ----------
/** Where a place is. Its name and id may change, and it is still the same receiver. */
export const siteOf = ({ kind, host, port, secure }: Site): string => `${kind} ${secure ? 'https' : 'http'} ${host} ${port}`;
/** Ids of the map tell the site. Those of the owner's list never have a colon. */
const isPicked = (id: string | null | undefined): id is string => typeof id === 'string' && id.startsWith('at:');
const pressed = new Map<string, ElsewherePlace>(); // places of the map that were asked for since the page was loaded, by the map's id
export const listed = (place: Site): ElsewherePlace | undefined => allPlaces().find((p) => siteOf(p) === siteOf(place));
/** What the station calls it now: once it is on the owner's list it has another id. */
const idNow = (place: ElsewherePlace): string => listed(place)?.id || place.id;
const called = new Map<string, string>(); // the map's id by that of the list, also once it is off the list again
const pickOf = (id: string): ElsewherePlace | undefined => pressed.get(id) ?? [...pressed.values()].find((p) => idNow(p) === id) ?? (allPlaces().some((p) => p.id === id) ? undefined : pressed.get(called.get(id) ?? ''));
let toldOfNever: (hosts: string[]) => void = () => {};
/** `fn` is called with the addresses that are never to be used, after a change of them. */
export function onNever(fn: (hosts: string[]) => void): void { toldOfNever = fn; }
export const neverUsed = (hosts: string[]): void => toldOfNever(hosts);
const ended = new Map<string, { why: string, at: ClockMs }>(); // how it ended with places of the map, by the map's id: { why, at }
export const endOf = (place: ElsewherePlace): { why: string, at: ClockMs } | undefined => ended.get(place.id);
export const forgetEnd = (place: ElsewherePlace): boolean => ended.delete(place.id);
let isOnCard: (place: ElsewherePlace | undefined) => boolean = () => false, tellCard: () => void = () => {};
/** `is` says whether the card on the map is about a place, which then tells how it goes, and `fn` is called when that may be something else. */
export function onCard(is: (place: ElsewherePlace | undefined) => boolean, fn: () => void): void { isOnCard = is; tellCard = fn; }

// ---------- which of them hear the frequency ----------
/** Ask, and again a little later while more may become known, but no longer than until it is `enough`. */
async function look(enough = () => false): Promise<void> {
  choosing = true;
  lookedAt = performance.now();
  await loadPlaces();
  for (const wait of AGAIN) {
    if (!shelf.reply?.asking || enough()) return;
    await new Promise((done) => setTimeout(done, wait));
    await loadPlaces();
  }
}
/** The row was opened by hand, so a place may soon be chosen. */
export function aboutToChoose(l: Listener): void { if (isOffered(l) && l.more && l.tab === 'sound') look(); }

const inTime = (s: number): string => s < 60 ? 'just now' : s < 3600 ? `${Math.floor(s / 60)} min ago` : `${Math.floor(s / 3600)} h ago`;
/** All places in the order to choose them in: those that were on this band lately, others that can hear the
 *  frequency, those nobody knows of, and those that can't. `away` was on another band a moment ago. */
function inOrder(l: Listener): Likely[] {
  const [from, to] = pass(l), lo: Hz = from * 1000, hi: Hz = to * 1000, { bands, at }: Partial<Dated> = shelf.reply ?? {};
  const covers = (span: [Hz, Hz]): boolean => Array.isArray(span) && span[0] <= lo && span[1] >= hi;
  return allPlaces().filter((p) => p.id).map((p) => {
    const { hears, seen, taken }: Partial<ElsewhereAbout> = bands?.[p.id] ?? {}, ago = seen && at != null ? seen.ago_s + (performance.now() - at) / 1000 : Infinity;
    const on = !!seen && covers([seen.low_hz, seen.high_hz]), can = on || (Array.isArray(hears) ? hears.some(covers) : null);
    const lately = on && ago < LATELY, away = !on && ago < JUST;
    const rank = lately ? 0 : can === false ? 5 : (can ? 1 : 3) + (away ? 1 : 0);
    const words = lately ? `on this band ${inTime(ago)}` : can === false ? '' : away ? `on another band ${inTime(ago)}` : can ? '' : 'band not known';
    return { id: p.id, name: p.name, can, away, taken: !!taken, rank, words, ago: lately ? ago : 0 };
  }).sort((a, b) => a.rank - b.rank || a.ago - b.ago);
}
const isWorthATry = (p: Likely): boolean => p.can !== false && !p.away && !p.taken;
/** What to begin with. When nobody is free it may be some that have to be waited for. */
function firstOnes(l: Listener): Likely[] {
  const able = inOrder(l).filter((p) => p.can !== false);
  return [isWorthATry, (p: Likely) => !p.away, () => true].map((likely) => able.filter(likely)).find((some) => some.length)?.slice(0, mostAtOnce()) ?? [];
}

// ---------- down the list until somebody is on this band ----------
// `hunt` of a listener has the ids that the page chose by itself and that weren't heard yet, `open`, and all that
// were asked since the press, `tried`. Whoever was chosen by name is never in it.
const startHunt = (l: Listener, open: string[] = []): void => { l.hunt = { open: new Set(open), tried: new Set(open), band: station.band?.id, f: l.f, words: '', busy: false }; };
/** The search that goes on, if any. It ends when the receiver is tuned far away. */
function huntOf(l: Listener): Hunt | null | undefined {
  if (l.hunt && (l.hunt.band !== station.band?.id || Math.abs(l.f - l.hunt.f) > FAR)) l.hunt = null;
  return l.hunt;
}
const nextOne = (l: Listener): Likely | undefined => inOrder(l).find((p) => isWorthATry(p) && !l.elsewhere?.wish.places.includes(p.id) && !l.hunt?.tried.has(p.id));
const failedOf = (l: Listener): PlaceNow[] => (l.elsewhere?.now?.places ?? []).filter((p) => l.hunt?.open.has(p.id) && FAILED.includes(p.state));
/** Put the next in place of each that failed, and `more` besides. */
async function goOn(l: Listener, more = 0): Promise<void> {
  const hunt = huntOf(l);
  if (!hunt || hunt.busy) return;
  for (const p of l.elsewhere?.now?.places ?? []) if (SOUNDS.includes(p.state)) hunt.open.delete(p.id);
  const [one] = failedOf(l);
  if (!one && !more) {
    if (!hunt.open.size) { l.hunt = null; l.onElsewhere?.(); }
    return;
  }
  if (one) hunt.words = `${one.name} ${STATES.get(one.state)?.[1]}. Trying the next.`;
  hunt.busy = true;
  l.onElsewhere?.();
  await loadPlaces(); // who is in use now, or was seen elsewhere, may have changed
  hunt.busy = false;
  if (huntOf(l) !== hunt || !l.elsewhere) return;
  const gone = failedOf(l).map((p) => p.id), { wish } = l.elsewhere, places = wish.places.filter((id) => !gone.includes(id));
  for (const id of gone) hunt.open.delete(id);
  let found = 0;
  for (let next; found < gone.length + more && places.length < mostAtOnce() && hunt.tried.size < TRIES && (next = nextOne(l)); found++) {
    places.push(next.id);
    hunt.open.add(next.id);
    hunt.tried.add(next.id);
  }
  if (!found) hunt.words = '';
  const why = hunt.open.size ? '' : hunt.tried.size >= TRIES && nextOne(l) ? `${TRIES} places were tried, and that is enough for now.` : NOBODY;
  if (why) l.hunt = null;
  if (!places.length) { leave(l); l.places = null; } else if (gone.length || found) want(l, { ...wish, places, only: wish.only != null && gone.includes(wish.only) ? null : wish.only }); else l.onElsewhere?.();
  if (why) news(why); else goOn(l);
}
/** One more, whichever is the next. */
function addNext(l: Listener): void { startHunt(l); goOn(l, 1); }

// ---------- what is asked for, and what the station says ----------
// `elsewhere` of a listener has the `wish`, when it was `asked`, or 0 once it was answered, and `now`, the station's last word.
const on = new Set<Listener>();
export const fits = (l: Pick<Listener, 'mode'>): boolean => VOICES.includes(l.mode);
export const isOffered = (l: Pick<Listener, 'mode'>): boolean => hasElsewhere() && fits(l);
export const isElsewhere = (l: Listener): boolean => !!l.elsewhere;
/** Whether it has a place on each side. */
export const isBeside = (l: Listener): boolean => l.elsewhere?.now?.play === 'beside' && !l.elsewhere.now.only;
/** Seconds its sound is held back, which is no replay. */
export const lateOf = (l: Listener): number => (l.elsewhere?.now?.late_ms || 0) / 1000;

const same = (a: Wish, b: Wish): boolean => a.play === b.play && a.only === b.only && a.places.join() === b.places.join();
function want(l: Listener, wish: Wish): void {
  if (!l.running || l.rid == null || !send('elsewhere', { id: l.rid, ...wish })) { l.onElsewhere?.(); return toast('This receiver isn\'t running right now.'); }
  on.add(l);
  l.elsewhere = { ...l.elsewhere, wish, asked: performance.now() };
  l.places = wish.places;
  l.way = wish.play;
  l.onElsewhere?.();
  tellCard();
}
/** Nobody takes a place without hearing it. Browsers want this to begin within the press. */
async function withSound(): Promise<boolean> {
  if (!isOn()) await listen(true);
  return wantsSound();
}
/** Hear it in one of the ways, or only here with null. `whyNot` says what is in the way, if anything is. */
export async function chooseWay(l: Listener, play: Play | null, whyNot: () => string = () => ''): Promise<void> {
  const waited = !!l.choice, choice = l.choice = play ? { play } : null; // another press meanwhile counts instead
  if (!play) { leave(l); if (waited) l.onElsewhere?.(); return; }
  if (l.elsewhere) l.choice = null;
  const sound = withSound();
  if (l.elsewhere) {
    if (l.trying) l.trying.only = false;
    return want(l, { ...l.elsewhere.wish, play, only: null });
  }
  // One from the map may be on the list by now.
  const before = () => (l.places ?? []).map((id) => { const pick = pickOf(id); return pick ? idNow(pick) : id; }).filter((id) => allPlaces().some((p) => p.id === id)).slice(0, mostAtOnce());
  l.onElsewhere?.();
  // The first time it is worth a moment to find out who hears this at all. Later it is only for adding another place.
  if (shelf.reply && before().length) look(); else await look(() => !!before().length || firstOnes(l).filter((p) => p.can && isWorthATry(p)).length >= mostAtOnce());
  const heard = await sound;
  if (l.choice !== choice) return;
  l.choice = null;
  const first = before().length ? [] : firstOnes(l), places = first.length ? first.map((p) => p.id) : before(), why = whyNot();
  if (heard && !l.gone && isOffered(l) && !l.elsewhere) {
    if (!shelf.reply) toast('The list of other receivers didn\'t come. Try again.');
    else if (why) toast(why);
    else if (places.length) {
      // Those that have to be waited for stay, since there was nobody else.
      if (first.length) startHunt(l, first.filter((p) => !p.taken).map((p) => p.id));
      return want(l, { places, play, only: null });
    } else if (allPlaces().length) toast('None of the other places can hear this frequency.');
  }
  l.onElsewhere?.();
}
/** Those that stay when another one is tried: the one that was only being tried makes room, unless it is on the list by now. For
 *  visitors, who have one at most, any other makes room at once. */
export const staying = (l: Listener): string[] => mostAtOnce() < 2 ? [] : (l.elsewhere?.wish.places ?? []).filter((id) => id !== l.trying?.id || !isPicked(id));
/** Hear a place of the map with ours, or `only` that one. What is heard already goes on until this one sounds. */
export async function usePlace(l: Listener, place: ElsewherePlace, only: boolean): Promise<void> {
  const choice: { play: Play } = l.choice = { play: l.elsewhere?.wish.play ?? l.way ?? 'best' }; // another press meanwhile counts instead
  const heard = await withSound();
  if (l.choice !== choice) return;
  l.choice = null;
  const id = idNow(place), wish = l.elsewhere?.wish, before = l.trying;
  if (!heard || l.gone || !l.running || !isOffered(l) || wish?.places.includes(id)) return l.onElsewhere?.();
  const others = staying(l), old = before ? before.old : l.pick;
  if (others.length >= Math.max(1, mostAtOnce())) return l.onElsewhere?.();
  pressed.set(place.id, place);
  ended.delete(place.id);
  l.hunt = null;
  l.trying = others.length ? { id, only, old: isPicked(old) && others.includes(old) ? old : null, since: 0 } : null;
  if (!others.length) l.pick = id;
  want(l, { places: [...others, id], play: choice.play, only: others.length ? wish?.only ?? null : only ? id : null });
}
/** The one that was tried stays, and the last one from the map goes. */
export function trade(l: Listener): void {
  if (!l.trying || !l.elsewhere) return;
  const { id, only, old } = l.trying, { wish } = l.elsewhere, next = { ...wish, places: wish.places.filter((p) => p !== old), only: only ? id : null };
  l.pick = id;
  l.trying = null;
  if (!same(wish, next)) want(l, next);
}
/** Leave these places. What else is heard goes on. */
function drop(l: Listener, ids: string[]): void {
  if (!l.elsewhere) return;
  const { wish } = l.elsewhere, t = l.trying, goes = (id: string | null | undefined): boolean => id != null && ids.includes(id), places = wish.places.filter((p) => !goes(p));
  if (goes(t?.id)) l.trying = null; else if (t && goes(t.old)) t.old = null;
  if (goes(l.pick)) l.pick = null;
  if (places.length) want(l, { ...wish, places, only: goes(wish.only) ? null : wish.only }); else leave(l);
}
export function leavePlace(l: Listener, id: string): void {
  l.hunt = null;
  drop(l, [id]);
}
/** If it was picked on the map, that says how it ended. */
function endPick(id: string, why: string): void { const pick = pickOf(id); if (pick) ended.set(pick.id, { why, at: performance.now() }); }
/** All of it is over, not by anybody's hand. */
function endAll(l: Listener, why: string): void {
  for (const id of l.elsewhere?.wish.places ?? []) endPick(id, why);
}
/** On the list a place has another id than on the map, until it is taken off again, and the station says which it means. True if one has another now. */
function rename(l: Listener, places: PlaceNow[]): boolean {
  const there = l.elsewhere, names = new Map<string, string>();
  if (!there) return false;
  const { wish } = there;
  // The station's word may have become the wish before this page knew which place it means.
  for (const id of new Set([...wish.places, l.pick, l.trying?.id, l.trying?.old])) {
    const pick = id && pickOf(id), now = pick && [idNow(pick), pick.id].find((o) => places.some((p) => p.id === o));
    if (!id || !pick || !now || now === id || places.some((p) => p.id === id)) continue;
    names.set(id, now);
    if (!isPicked(now)) called.set(now, pick.id);
  }
  if (!names.size) return false;
  const of = <T extends string | null | undefined>(id: T): T | string => id == null ? id : names.get(id) ?? id;
  there.wish = { ...wish, places: wish.places.map(of), only: of(wish.only) };
  l.pick = of(l.pick);
  if (l.trying) Object.assign(l.trying, { id: of(l.trying.id), old: of(l.trying.old) } satisfies Partial<typeof l.trying>);
  return true;
}
const strange = new Set<string>(); // ids of the station's that the list was asked for
/** Another page may have put a place on the list, or the answer to "Keep" is still on its way. */
function lookUp(places: PlaceNow[]): void {
  const ids = places.map((p) => p.id).filter((id) => id !== OURS && !isPicked(id) && !strange.has(id) && !allPlaces().some((p) => p.id === id));
  if (!ids.length) return;
  for (const id of ids) strange.add(id);
  loadPlaces().then((there) => { if (!there) for (const id of ids) strange.delete(id); });
}
/** The list is here, so what the station said last may mean more now. */
function listCame(): void {
  for (const { id } of allPlaces()) strange.delete(id);
  for (const l of [...on]) {
    if (!rename(l, l.elsewhere?.now?.places ?? [])) continue;
    mindPicks(l);
    l.onElsewhere?.();
    tellCard();
  }
  toldOfList();
}
/** Places that were picked on the map and can't be heard. Those on the list may be waited for, but not while something else plays instead. */
const endedOf = (l: Listener): PlaceNow[] => (l.elsewhere?.now?.places ?? []).filter((p) => l.elsewhere?.wish.places.includes(p.id) && FAILED.includes(p.state) && !l.hunt?.open.has(p.id) && pickOf(p.id) && (p.state !== 'waiting' || isPicked(p.id) || l.trying?.id === p.id));
/** Leave what came to nothing, and change over once the one that is tried sounds. */
function mindPicks(l: Listener): void {
  const failed = endedOf(l);
  if (failed.length) {
    const why = (p: PlaceNow): string => p.why || `${p.name} ${STATES.get(p.state)?.[1]}.`;
    for (const p of failed) endPick(p.id, why(p));
    drop(l, failed.map((p) => p.id));
    const p = failed.find((q) => !isOnCard(pickOf(q.id)));
    if (p) news(`${p.why ? `${p.name}: ` : ''}${why(p)} ${stillHeard(l)}`);
  }
  const t = l.trying, state = t && l.elsewhere?.now?.places.find((p) => p.id === t.id)?.state;
  if (state === 'ready' || t?.only && state === 'lining_up') trade(l); else if (t && state === 'lining_up') t.since ||= performance.now();
}
const otherHeard = (l: Listener, but?: string): string | null | undefined => l.elsewhere && placesOf(l.elsewhere).find((p) => p.id !== OURS && p.id !== but && shareOf(p) > HEARD)?.name;
export const stillHeard = (l: Listener): string => { const name = otherHeard(l); return name ? `You still hear ${name}.` : 'You hear ours.'; };
/** How it goes with a place of the map, in the receiver `first` if that has it: the receiver, its `wish`, what the station says of the
 *  place, the name of another one that is heard, and how it is tried. */
export function useOf(place: ElsewherePlace, first: Listener | null | undefined): Use | null {
  const id = idNow(place), has = (l: Listener | null | undefined): string | undefined => l?.elsewhere?.wish.places.find((p) => p === place.id || p === id || pickOf(p)?.id === place.id), l = has(first) ? first : [...on].find(has);
  const mine = has(l);
  if (!l?.elsewhere || !mine) return null;
  const all = placesOf(l.elsewhere), t = l.trying?.id === mine ? l.trying : null;
  return { l, id: mine, wish: l.elsewhere.wish, now: all.find((p) => p.id === mine), heard: otherHeard(l, mine), since: t?.since, old: t?.old && all.find((p) => p.id === t.old)?.name };
}
/** Sites that are heard now, and the color of the receiver that hears each. `find` gives the site of an id of the map. */
export function heardSites(find: (id: string) => Site | undefined): Map<string, string | undefined> {
  const out = new Map<string, string | undefined>();
  for (const l of on) for (const p of l.elsewhere?.now?.places ?? []) {
    if (p.id === OURS || shareOf(p) <= HEARD) continue;
    const place = isPicked(p.id) ? find(p.id) : allPlaces().find((o) => o.id === p.id);
    if (place) out.set(siteOf(place), l.color);
  }
  return out;
}

function leave(l: Listener, why?: string): void {
  if (!l.elsewhere) return;
  // Who was signed out has nothing to leave: the station ended it with the connection.
  if (station.features.has('elsewhere') && l.rid != null) {
    send('elsewhere', { id: l.rid, places: [], play: 'best' });
    l.leftAt = performance.now();
  }
  forget(l);
  if (why) toast(why);
}
/** It is over, at the station's end too. */
export function forget(l: Listener): void {
  if (!on.delete(l)) return;
  // Who was never heard is not what was used last.
  const { hunt } = l;
  if (hunt) l.places = l.places?.filter((id) => !hunt.open.has(id));
  l.elsewhere = l.hunt = l.trying = l.pick = null;
  l.silentSince = 0;
  askWhetherHere();
  l.onElsewhere?.();
  tellCard();
}
/** A new receiver takes the place of one that had this, as after a connection that broke. */
export function lost(l: Listener): void {
  const wish = l.elsewhere?.wish;
  l.leftAt = 0;
  endAll(l, 'Connection to this station lost.');
  forget(l);
  // Coming back by itself could be the quick return that other stations ban for.
  if (!wish) return;
  // One from the map isn't asked twice by itself, and so soon it would only be turned away.
  const places = wish.places.filter((id) => !isPicked(id)), back = { ...wish, places, only: isPicked(wish.only) ? null : wish.only };
  toast('Connection to this station lost. Other places disconnected.', places.length ? async () => { if (await withSound() && !l.gone && isOffered(l)) want(l, back); } : undefined, undefined, 'Turn on again');
}

/** The station refused a change of what goes on, so that is as it said last. */
export function refused(l: Listener): void {
  if (!l.elsewhere?.now?.play) return;
  const { play, only = null, places } = l.elsewhere.now;
  l.places = places.map((p) => p.id).filter((id) => id !== OURS);
  l.hunt = l.trying = null;
  l.elsewhere = { ...l.elsewhere, wish: { play, only, places: l.places }, asked: 0 };
  loadPlaces(); // a place may have left the list
  l.onElsewhere?.();
}
/** Said without taking away an Undo, since this may be what came of what can be undone. */
const news = (words: string): void => canUndo() ? say(words) : toast(words);

/** Whether nothing of it comes out here: the sound is off or was stopped by a phone call, it is muted or turned down, or another one is solo. */
function isSilent(l: Listener): boolean {
  const s = soundOf(l.rid);
  return !isOn() || !store.volume || !s?.left && !s?.right;
}
setInterval(() => {
  for (const l of [...on]) {
    if (!isSilent(l)) l.silentSince = 0;
    else if (performance.now() - (l.silentSince ||= performance.now()) > SILENT) {
      endAll(l, `No sound here for ${SILENT / 1000} s.`);
      leave(l);
      news(`No sound here for ${SILENT / 1000} s. Other places disconnected.`);
    }
  }
}, 1000);

/** The station's word on it. */
export function heardFrom(l: Listener, m: Told): void {
  const left = !!l.leftAt && performance.now() - l.leftAt < ANSWERS;
  if (!m.play) {
    if (left) { l.leftAt = 0; return; } // that is the one that was left, even if there is a new one
    if (!l.elsewhere) return;
    endAll(l, m.why ?? 'Disconnected.');
    forget(l);
    return news(`You hear only this station now. ${m.why ?? ''}`.trim());
  }
  if (left) return;
  const places = Array.isArray(m.places) ? m.places : [], said: Wish = { play: m.play, only: m.only ?? null, places: places.map((p) => p.id).filter((id) => id !== OURS) };
  rename(l, places);
  lookUp(places);
  const { wish = said, asked = 0, now: before, stayed = -Infinity }: Partial<Elsewhere> = l.elsewhere ?? {}, waits = asked && !same(wish, said) && performance.now() - asked < ANSWERS;
  if (performance.now() - stayed < ANSWERS) m = { ...m, ends_in_s: null };
  on.add(l);
  l.elsewhere = { wish: waits ? wish : said, asked: waits ? asked : 0, now: m, stayed };
  huntOf(l);
  if (!failedOf(l).length && !endedOf(l).length) tellLoss(before?.places, places);
  askWhetherHere();
  mindPicks(l);
  l.onElsewhere?.();
  tellCard();
  if (l.elsewhere) goOn(l);
}
const isComing = (p: PlaceNow): boolean => p.id !== OURS && COMING.includes(p.state);
/** Sound never just stops: ours goes on, and when the last other place is gone that is said once. */
function tellLoss(before: PlaceNow[] | undefined, places: PlaceNow[]): void {
  if (before && !before.some(isComing) || places.some(isComing)) return;
  const p = places.find((q) => q.id !== OURS && before?.some((o) => o.id === q.id && isComing(o))) ?? places.find((q) => q.id !== OURS);
  if (p) news(`${p.why ? `${p.name}: ${p.why}` : `${p.name} ${STATES.get(p.state)?.[1] ?? 'is gone'}.`} You hear ours.`);
}

// ---------- whether somebody is still there ----------
let question = '';
const isShown = (): boolean => !$('notice').hidden && $('notice').querySelector('span')! /* index.html has it there */.textContent === question;
const ending = (): Listener[] => [...on].filter((l) => Number.isFinite(l.elsewhere?.now?.ends_in_s));
/** Other people's receivers aren't held for a room with nobody in it. Only a press counts as an answer. */
function askWhetherHere(): void {
  const all = ending(), was = question;
  if (!all.length) { if (was && isShown()) hideNotice(); question = ''; return; }
  const minutes = Math.max(1, Math.ceil(Math.min(...all.map((l) => l.elsewhere?.now?.ends_in_s ?? Infinity)) / 60));
  const words = `Still listening from elsewhere? It ends in ${minutes} minute${minutes === 1 ? '' : 's'}.`;
  if (words === was || was && !isShown()) return; // something else is said there now, and the window has a button as well
  question = words;
  notice(words, 'Still listening', stillHere);
  if (!was) say(words);
}
function stillHere(): void {
  for (const l of ending()) {
    if (!l.elsewhere?.now || l.rid == null) continue;
    l.elsewhere = { ...l.elsewhere, now: { ...l.elsewhere.now, ends_in_s: null }, stayed: performance.now() };
    send('elsewhere', { id: l.rid, ...l.elsewhere.wish, still_here: true });
    l.onElsewhere?.();
  }
  askWhetherHere();
}

// ---------- in words ----------
const shareOf = (p: Partial<PlaceNow>): number => clamp(Number(p.share) || 0, 0, 1);
/** Ours first. Until the station has said something about a place, it is being connected to. */
function placesOf({ wish, now }: Elsewhere): Seen[] {
  const told = new Map<string, PlaceNow>((now?.places ?? []).map((p) => [p.id, p]));
  return [OURS, ...wish.places].map((id): Seen => ({ state: id === OURS ? 'ready' : 'connecting', name: (allPlaces().find((p) => p.id === id) ?? pickOf(id))?.name ?? 'Another place', ...told.get(id), id, ...(id === OURS && { name: 'Ours' }) }));
}
const inWords = (names: string[]): string => names.length < 2 ? names.join() : `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
/** What is heard now, for the label on the picture. Nothing while it is off. */
export function elsewhereWords(l: Listener): string {
  if (!l.elsewhere) return '';
  const { play, only } = l.elsewhere.wish, heard = placesOf(l.elsewhere).filter((p) => shareOf(p) > HEARD), other = heard.find((p) => p.id !== OURS);
  const names = heard.map((p) => p.id === OURS ? 'ours' : p.name);
  if (heard.length < 2) return `Hearing ${only && heard[0]?.id === only ? 'only ' : ''}${names[0] ?? 'ours'}`;
  if (play === 'beside') return `Ours left, ${other?.name} right`;
  return play === 'blend' ? `Blending ${inWords(names)}` : `Hearing ${inWords(names)}`;
}
const partOf = (share: number): string => share <= HEARD ? '' : share >= .6 ? 'most of it' : share >= .25 ? 'part of it' : 'a little';
/** How a place does, in a few words. */
export function wordsOf(p: Seen, { play, only }: Wish): string {
  const share = shareOf(p), db = p.clear_db != null && Number.isFinite(p.clear_db) && SOUNDS.includes(p.state) ? `${Math.round(p.clear_db)} dB` : '';
  return [db, STATES.get(p.state)?.[0] ?? 'not known', play === 'blend' && !only ? partOf(share) : share > HEARD ? 'heard now' : ''].filter(Boolean).join(', ') || 'ready';
}

// ---------- the row in the window ----------
function build(l: Shown, box: HTMLElement): void {
  const row = el('div', 'row'), ways = el('div', 'seg'), add = text('button', 'Add a receiver', 'ad'), more = el('select'), still = text('button', 'Still listening', 'still');
  ways.setAttribute('role', 'group');
  ways.setAttribute('aria-label', 'Elsewhere');
  ways.append(...WAYS.map(([play, name, why]) => { const b = text('button', name); b.title = why; b.onclick = () => l.acts.elsewhere(play); return b; }));
  add.onclick = l.acts.addPlace;
  row.append(text('span', 'Elsewhere'), ways, add);
  more.setAttribute('aria-label', 'Listen from another place, too');
  more.onchange = () => {
    if (more.value === NEXT) return addNext(l);
    l.hunt = null;
    if (!l.elsewhere) return;
    const { wish } = l.elsewhere; want(l, { ...wish, places: [...wish.places, more.value] });
  };
  // Up to date before it opens. While it is open nothing moves under the finger, unless the frequency or the list changes.
  more.onpointerdown = more.onfocus = () => { fillMore(l, more, true); if (performance.now() - lookedAt > ANSWERS) look(); };
  still.onclick = stillHere;
  box.append(row, el('ul', 'places'), el('p'), more, still);
}
function buildPlace(l: Listener, id: string): HTMLLIElement {
  const li = el('li'), b = el('button', 'one'), off = text('button', '×', 'off');
  b.append(el('b'), el('span'), el('i'));
  // Pressed again it goes back to all of them.
  b.onclick = () => { l.trying = null; if (!l.elsewhere) return; const { wish } = l.elsewhere; want(l, { ...wish, only: wish.only === id ? null : id }); };
  off.onclick = () => leavePlace(l, id);
  li.dataset.id = id;
  li.append(b, ...(id === OURS ? [] : [off]), el('p'));
  return li;
}
function showPlace(li: HTMLElement, p: Seen, wish: Wish): void {
  // buildPlace() made them; only ours has no `off`.
  const b = li.querySelector<HTMLButtonElement>('.one')!, off = li.querySelector<HTMLButtonElement>('.off'), name = li.querySelector('b')!, words = li.querySelector('span')!, line = li.querySelector('i')!, why = li.querySelector('p')!, sounds = SOUNDS.includes(p.state), chosen = wish.only === p.id;
  name.textContent = p.name;
  words.textContent = wordsOf(p, wish);
  line.style.transform = `scaleX(${sounds ? clamp((Number(p.clear_db) || 0) / FULL, 0, 1).toFixed(2) : 0})`;
  li.classList.toggle('now', shareOf(p) > HEARD);
  b.disabled = !sounds && !chosen;
  b.setAttribute('aria-pressed', chosen);
  b.title = chosen ? 'Back to all of them' : `Hear only ${p.id === OURS ? 'ours' : p.name}`;
  if (off) { off.title = 'Leave this place'; off.setAttribute('aria-label', `Leave ${p.name}`); }
  why.textContent = p.why ?? '';
  why.hidden = !why.textContent;
}
/** The places to add. Those that can't hear the frequency come last, under a line that says so. */
function fillMore(l: Listener, more: HTMLSelectElement, now?: boolean): void {
  const wish = l.elsewhere?.wish, spare = wish && wish.places.length < mostAtOnce() ? inOrder(l).filter((p) => !wish.places.includes(p.id)) : [];
  more.hidden = !spare.length;
  const next = spare.some(isWorthATry);
  const key = JSON.stringify([pass(l), spare.map((p) => [p.id, p.name]).sort()]), words = JSON.stringify([next, spare.map((p) => [p.id, p.can === false, p.words])]);
  const isOpen = !now && document.activeElement === more;
  if (more.dataset.key !== key || more.dataset.words !== words && !isOpen) {
    Object.assign(more.dataset, { key, words });
    const option = (p: Likely): HTMLOptionElement => { const o = text('option', p.words ? `${p.name}, ${p.words}` : p.name); o.value = p.id; return o; };
    const first = text('option', 'Add another place'), rest = el('optgroup'), can = spare.filter((p) => p.can !== false), others = spare.filter((p) => p.can === false);
    const best = text('option', 'The next best one');
    first.value = '';
    best.value = NEXT;
    rest.label = 'Not on this band';
    rest.append(...others.map(option));
    more.replaceChildren(first, ...(next ? [best] : []), ...can.map(option), ...(others.length ? [rest] : []));
  }
  if (!isOpen) more.value = '';
}
/** Bring the row up to date. Whoever may no longer have it doesn't go on taking somebody's place. */
export function showElsewhere(l: Shown, box: HTMLElement): void {
  l.offered = isOffered(l);
  if (!l.offered) leave(l, fits(l) ? '' : 'Elsewhere works only on USB, LSB, AM and SAM. Other places disconnected.');
  box.hidden = !l.offered;
  if (!l.offered) return box.replaceChildren(); // the names of the places may be the owner's alone
  if (!l.more) return;
  if (!box.firstChild) build(l, box); // most people never have it
  if (performance.now() - askedAt > FRESH) loadPlaces();
  // build() made them.
  const list = box.querySelector<HTMLElement>('.places')!, why = box.querySelector<HTMLElement>(':scope > p')!, more = box.querySelector('select')!, still = box.querySelector<HTMLElement>('.still')!, ways = box.querySelector<HTMLElement>('.seg')!, add = box.querySelector<HTMLElement>('.ad')!, wish = l.elsewhere?.wish, now = l.elsewhere?.now;
  const none = !wish && !!shelf.reply && !allPlaces().length;
  ways.hidden = none;
  add.hidden = !none || !isOwner();
  WAYS.forEach(([play], i) => ways.children[i]?.setAttribute('aria-pressed', play === (wish?.play ?? l.choice?.play ?? null)));
  list.hidden = !wish;
  const places = l.elsewhere ? placesOf(l.elsewhere) : [];
  for (const li of [...list.querySelectorAll('li')]) if (!places.some((p) => p.id === li.dataset.id)) li.remove();
  places.forEach((p, i) => {
    let li = [...list.querySelectorAll('li')].find((e) => e.dataset.id === p.id);
    if (!li) list.insertBefore(li = buildPlace(l, p.id), list.children[i] ?? null);
    if (wish) showPlace(li, p, wish);
  });
  why.textContent = none && !isOwner() ? 'Pick a receiver on the map: World, Show, Receivers.' : huntOf(l)?.words || (now?.why ?? (l.choice && shelf.reply?.asking ? 'Finding out which places hear this frequency…' : ''));
  why.hidden = !why.textContent;
  still.hidden = !Number.isFinite(now?.ends_in_s);
  fillMore(l, more);
}
