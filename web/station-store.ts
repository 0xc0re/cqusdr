// What the station is called, whom it tells and what it lets people do, and its passwords and the settings
// that live in config.toml. Each is saved by itself, with what it was on this page.
import { forgetDay } from './day.js';
import { loadLinks } from './link-out.js';
import { loadRadios } from './radio-store.js';
import { ask, differing, kept, presently, redraw, same, setFields, tell } from './settings-kit.js';
import { station as here } from './state.js';
import { likewise } from './together.js';
import { keysOf, toast } from './util.js';
import type { LinksSettings, MostAtOnce, Net, NewSecrets, Options, OptionsChange, StationSettings } from './protocol-types.js';
import type { Answer, Change, Fields, Shelf } from './settings-kit.js';

/** A net as this page has it: one that was just added has only a name and a frequency until the server says the rest. */
export type NetNow = Pick<Net, 'name' | 'freq_hz'> & Partial<Net>;
/** What config.toml says. Until the server has answered nothing is switched on, and there are no limits yet. */
export type OptionsNow = Omit<Options, 'nets' | 'links' | 'limits'> & { nets: NetNow[], links: Partial<LinksSettings>, limits?: MostAtOnce };
/** Every setting by what the server calls it. */
type Settings = Omit<OptionsNow, 'links'> & Partial<LinksSettings>;
type One = keyof Settings;

const about: Shelf<Answer<'GET', '/api/station'>, Partial<StationSettings>> = kept({
  load: () => ask('GET', '/api/station'),
  part: (reply): Partial<StationSettings> => reply?.station ?? {},
  send: (from, to) => ask('PATCH', '/api/station', differing(from, to)),
  after: (from, to) => {
    // Whoever comes next sees it, and so does this page.
    const all = about.reply;
    if (all && (from.name !== to.name || from.about !== to.about)) {
      document.title = here.name = to.name || all.usual_name;
      document.querySelector<HTMLMetaElement>('meta[name=description]')!.content = to.about || all.usual_about; // index.html has it
    }
    // Where decoders listen and when the sun rises depend on these.
    if (from.grid !== to.grid || from.region !== to.region) loadRadios();
    if (from.forget_heard !== to.forget_heard) forgetDay();
  },
});
export const loadStation = about.refresh;
/** Everything the server says about the station, such as how the reports go. */
export const stationReply = (): Answer<'GET', '/api/station'> | null => about.reply;
export const stationNow = (): Partial<StationSettings> => about.now;
export const setStation = (change: Fields<Partial<StationSettings>>, words: string): Promise<boolean> => setFields(about, change, words);
/** Passwords only go in; the page learns whether there is one. The one before can't be brought back, so another
 *  one waits a moment. An empty one is forgotten. */
export function setSecret(key: keyof NewSecrets, value: string, name: string): void {
  const send = async (v: string, words: string, undo?: () => void): Promise<void> => {
    const reply = await ask('PUT', '/api/station/secrets', { [key]: v });
    if (reply.failed == null) { about.take(reply); tell(words, undo); }
    redraw();
  };
  if (!about.reply?.secrets?.[key]) return void send(value, `${name}: set`, () => send('', 'As it was.'));
  presently(value ? `Changing: ${name}.` : `Forgetting: ${name}.`, () => send(value, value ? `${name} is changed.` : `${name} is forgotten.`));
}

// ---------- config.toml ----------
const NONE: OptionsNow = { chat: false, speech: null, nets: [], links: {}, trusted_proxies: [], origins: [] };
const LINKS = ['control', 'raw', 'sound'] as const, isLink = (one: string): boolean => LINKS.some((k) => k === one);
/** What the server calls a setting, and where it is in what it says. */
const read = <K extends One>(options: OptionsNow, one: K): Settings[K] => ({ ...options, ...options.links })[one];
const write = <K extends One>(options: OptionsNow, one: K, value: Settings[K]): OptionsNow => isLink(one) ? { ...options, links: { ...options.links, [one]: value } } : { ...options, [one]: value };
/** All but the nets. */
const ALL = ['chat', 'speech', 'trusted_proxies', 'origins', 'limits', ...LINKS] as const;
const file = kept({
  load: () => ask('GET', '/api/options'),
  part: (reply): OptionsNow => reply?.options ?? NONE,
  send: (from, to) => {
    const one = ALL.find((k) => !same(read(from, k), read(to, k)));
    if (one) return ask('PUT', '/api/options', { set: one, was: read(from, one) ?? null, now: read(to, one) ?? null } as OptionsChange); // both are values of that one
    // Of nets, one at a time comes, goes or is changed.
    const gone = from.nets.find((n) => !to.nets.some((o) => same(n, o))) ?? null, come = to.nets.find((n) => !from.nets.some((o) => same(n, o))) ?? null;
    return ask('PUT', '/api/options', { set: 'net', was: gone, now: come, ...(come && !gone && { at: to.nets.indexOf(come) }) });
  },
  after: (from, to) => { if (!same(from.links, to.links)) loadLinks(); },
});
export const loadOptions = file.refresh;
export const options = (): OptionsNow => file.now;
export const optionsReply = (): Answer<'GET', '/api/options'> | null => file.reply;
/** What the owner has to know about the file itself: a title and a sentence, or nothing. */
export function aboutFile(): [title: string, words: string] | null {
  const { mistake, restart } = file.reply ?? {};
  if (mistake) return ['There is a mistake in config.toml', `cqusdr won't start again until it is put right: ${mistake}`];
  return restart ? ['config.toml was changed by hand', 'What was written there counts after cqusdr is restarted.'] : null;
}
/** `next` is the new value, or makes it from the old one, so that two who add to a list both get their way. */
export function setOption<K extends One>(one: K, next: Settings[K] | ((old: Settings[K]) => Settings[K]), words: string): Promise<boolean> {
  const make = typeof next === 'function' ? next : () => next, touches = typeof next === 'function' ? undefined : (all: OptionsNow) => read(all, one);
  return file.change((all) => write(all, one, make(read(all, one))), words, { touches, back: (was, now) => {
    const old = read(was, one), list = (all: OptionsNow): unknown[] => { const v = read(all, one); return Array.isArray(v) ? v : []; };
    if (!Array.isArray(old)) return (all: OptionsNow) => write(all, one, old);
    return (all: OptionsNow) => write(all, one, likewise(list(now), list(was), list(all)) as Settings[K]); // the same kind of list
  } });
}
/** One of the limits, which are kept together. */
export function setLimit(key: keyof MostAtOnce, value: number, words: string): Promise<boolean> {
  const only = (all: OptionsNow): number | undefined => all.limits?.[key], put = (v: number | undefined) => (all: OptionsNow): OptionsNow => v == null || !all.limits ? all : { ...all, limits: { ...all.limits, [key]: v } };
  return file.change(put(value), words, { touches: only, back: (was) => put(only(was)) });
}
/** Where a net is in the list by now. It has no name of its own but what people call it, which may have changed. */
function placeOf(all: NetNow[], net: NetNow): number {
  const fits: ((n: NetNow) => boolean)[] = [(n) => same(n, net), (n) => n.name === net.name && n.freq_hz === net.freq_hz, (n) => n.name === net.name, (n) => n.freq_hz === net.freq_hz];
  for (const fit of fits) { const at = all.findIndex(fit); if (at > -1) return at; }
  return -1;
}
/** Change some of what is known of a net, and leave the rest to whoever else changes that. */
export async function editNet(net: NetNow, change: Partial<Net>, words: string): Promise<void> {
  const some = (n: NetNow): Record<string, unknown> => Object.fromEntries(keysOf(change).map((k) => [k, n[k] ?? null])), old = some(net);
  const put = (from: NetNow, more: Record<string, unknown>, was: Record<string, unknown>): Change<OptionsNow> => (all, replaces) => {
    const at = placeOf(all.nets, from), there = all.nets[at];
    if (!there) return all;
    if (!same(some(there), was)) replaces();
    return { ...all, nets: all.nets.map((n, k) => k === at ? { ...n, ...more } : n) };
  };
  const good = await file.change(put(net, change, old), words, { back: (was, now) => { const is = now.nets.find((n) => !was.nets.some((o) => same(n, o))); return is ? put(is, old, some(is)) : null; } });
  if (good && placeOf(file.now.nets, { ...net, ...change }) < 0) toast(`${net.name} was removed meanwhile.`);
}
export const port = (v: number): boolean => { if (Number.isInteger(v) && v > 0 && v < 65536) return true; toast('A port is a number from 1 to 65535.'); return false; };
