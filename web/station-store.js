// What the station is called, whom it tells and what it lets people do, and its passwords and the settings
// that live in config.toml. Each is saved by itself, with what it was on this page.
import { forgetDay } from './day.js';
import { loadLinks } from './link-out.js';
import { loadRadios } from './radio-store.js';
import { ask, differing, kept, presently, redraw, same, setFields, tell } from './settings-kit.js';
import { station as here } from './state.js';
import { likewise } from './together.js';
import { toast } from './util.js';

const about = kept({
  load: () => ask('GET', '/api/station'),
  part: (reply) => reply?.station ?? {},
  send: (from, to) => ask('PATCH', '/api/station', differing(from, to)),
  after: (from, to) => {
    // Whoever comes next sees it, and so does this page.
    if (from.name !== to.name || from.about !== to.about) {
      const all = about.reply;
      document.title = here.name = to.name || all.usual_name;
      document.querySelector('meta[name=description]').content = to.about || all.usual_about;
    }
    // Where decoders listen and when the sun rises depend on these.
    if (from.grid !== to.grid || from.region !== to.region) loadRadios();
    if (from.forget_heard !== to.forget_heard) forgetDay();
  },
});
export const loadStation = about.refresh;
/** Everything the server says about the station, such as how the reports go. */
export const stationReply = () => about.reply;
export const stationNow = () => about.now;
export const setStation = (change, words) => setFields(about, change, words);
/** Passwords only go in; the page learns whether there is one. The one before can't be brought back, so another
 *  one waits a moment. An empty one is forgotten. */
export function setSecret(key, value, name) {
  const send = async (v, words, undo) => {
    const reply = await ask('PUT', '/api/station/secrets', { [key]: v });
    if (reply.failed == null) { about.take(reply); tell(words, undo); }
    redraw();
  };
  if (!about.reply.secrets?.[key]) return void send(value, `${name}: set`, () => send('', 'As it was.'));
  presently(value ? `Changing: ${name}.` : `Forgetting: ${name}.`, () => send(value, value ? `${name} is changed.` : `${name} is forgotten.`));
}

// ---------- config.toml ----------
const NONE = { chat: false, speech: null, nets: [], links: {}, trusted_proxies: [], origins: [] };
const LINKS = ['control', 'raw', 'sound'];
/** What the server calls a setting, and where it is in what it says. */
const read = (options, one) => LINKS.includes(one) ? options.links[one] : options[one];
const write = (options, one, value) => LINKS.includes(one) ? { ...options, links: { ...options.links, [one]: value } } : { ...options, [one]: value };
const file = kept({
  load: () => ask('GET', '/api/options'),
  part: (reply) => reply?.options ?? NONE,
  send: (from, to) => {
    const one = ['chat', 'speech', 'trusted_proxies', 'origins', 'limits', ...LINKS].find((k) => !same(read(from, k), read(to, k)));
    if (one) return ask('PUT', '/api/options', { set: one, was: read(from, one) ?? null, now: read(to, one) ?? null });
    // Of nets, one at a time comes, goes or is changed.
    const gone = from.nets.find((n) => !to.nets.some((o) => same(n, o))) ?? null, come = to.nets.find((n) => !from.nets.some((o) => same(n, o))) ?? null;
    return ask('PUT', '/api/options', { set: 'net', was: gone, now: come, ...(come && !gone && { at: to.nets.indexOf(come) }) });
  },
  after: (from, to) => { if (!same(from.links, to.links)) loadLinks(); },
});
export const loadOptions = file.refresh;
export const options = () => file.now;
export const optionsReply = () => file.reply;
/** What the owner has to know about the file itself: a title and a sentence, or nothing. */
export function aboutFile() {
  const { mistake, restart } = file.reply ?? {};
  if (mistake) return ['There is a mistake in config.toml', `cqusdr won't start again until it is put right: ${mistake}`];
  return restart ? ['config.toml was changed by hand', 'What was written there counts after cqusdr is restarted.'] : null;
}
/** `next` is the new value, or makes it from the old one, so that two who add to a list both get their way. */
export function setOption(one, next, words) {
  const make = typeof next === 'function' ? next : () => next, touches = typeof next === 'function' ? undefined : (all) => read(all, one);
  return file.change((all) => write(all, one, make(read(all, one))), words, { touches, back: (was, now) => {
    const old = read(was, one);
    if (!Array.isArray(old)) return (all) => write(all, one, old);
    const is = read(now, one);
    return (all) => write(all, one, likewise(is, old, read(all, one)));
  } });
}
/** One of the limits, which are kept together. */
export function setLimit(key, value, words) {
  const only = (all) => all.limits[key], put = (v) => (all) => ({ ...all, limits: { ...all.limits, [key]: v } });
  return file.change(put(value), words, { touches: only, back: (was) => put(only(was)) });
}
/** Where a net is in the list by now. It has no name of its own but what people call it, which may have changed. */
function placeOf(all, net) {
  const fits = [(n) => same(n, net), (n) => n.name === net.name && n.freq_hz === net.freq_hz, (n) => n.name === net.name, (n) => n.freq_hz === net.freq_hz];
  for (const fit of fits) { const at = all.findIndex(fit); if (at > -1) return at; }
  return -1;
}
/** Change some of what is known of a net, and leave the rest to whoever else changes that. */
export async function editNet(net, change, words) {
  const some = (n) => Object.fromEntries(Object.keys(change).map((k) => [k, n[k] ?? null])), old = some(net);
  const put = (from, more, was) => (all, replaces) => {
    const at = placeOf(all.nets, from);
    if (at < 0) return all;
    if (!same(some(all.nets[at]), was)) replaces();
    return { ...all, nets: all.nets.map((n, k) => k === at ? { ...n, ...more } : n) };
  };
  const good = await file.change(put(net, change, old), words, { back: (was, now) => { const is = now.nets.find((n) => !was.nets.some((o) => same(n, o))); return is && put(is, old, some(is)); } });
  if (good && placeOf(file.now.nets, { ...net, ...change }) < 0) toast(`${net.name} was removed meanwhile.`);
}
export const port = (v) => { if (Number.isInteger(v) && v > 0 && v < 65536) return true; toast('A port is a number from 1 to 65535.'); return false; };
