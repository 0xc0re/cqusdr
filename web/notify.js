// Notifications from the browser, for those who switch them on. The browser is only asked for
// permission after a click here, and nothing is shown while this page is being used.
import { allMarks } from './bookmarks.js';
import { signalsAt } from './signals.js';
import { live } from './clock.js';
import { save, station, store } from './state.js';
import { flip as toggle, field, labeled, lead, redraw, row, tell } from './settings-kit.js';
import { onNews, onRead, onWarning } from './words.js';
import { mhz, toast } from './util.js';
import { findCall, MOST, readCall, setWatched, watched } from './watch.js';

const KINDS = {
  mark: ['A bookmark is on the air', 'Such as a net, on a frequency you or the station saved'],
  call: ['My call sign is heard', 'In FT8, Morse or captions'],
  watch: ['A call sign I watch for is heard', `K1ABC, or VK9* for all that begin so. ${MOST} at most, with commas between them. Activity marks them, too`],
  storm: ['Weather and emergency alerts', 'While the radio hears weather radio'],
  picture: ['A new picture', 'When one is in the gallery'],
};
const QUIET = 60_000, AGAIN = 10 * 60_000, SURE = 3; // a bookmark has to be quiet this long, waits this long, and is seen this often
const wants = (kind) => store.notify?.[kind] === true;
/** A page of the settings. */
export function notifyPage() {
  const call = labeled(field(store.call, (v) => { const was = store.call; keepCall(v.toUpperCase()); tell(v ? `Your call sign: ${store.call}` : 'No call sign', () => keepCall(was)); }, { maxLength: 12, autocapitalize: 'characters', placeholder: 'Call sign', className: 'short' }), 'Your call sign');
  return [lead('They come while this page is open, in this browser only.'), ...Object.entries(KINDS).map(([kind, [name, why]]) => row(name, why, ...(kind === 'call' ? [call] : kind === 'watch' ? [watchField()] : []), toggle(wants(kind), (on) => set(kind, on))))];
}
function watchField() {
  const list = watched();
  return labeled(field(list.join(', '), (v) => {
    const all = [...new Set(v.split(/[\s,;]+/).filter(Boolean))], wrong = all.find((c) => !readCall(c));
    if (wrong) { toast(`“${wrong}” is not a call sign or the beginning of one, so nothing was changed.`); return false; }
    const calls = [...new Set(all.map(readCall))];
    if (calls.length > MOST) { toast(`${calls.length} call signs are too many. ${MOST} are the most, so nothing was changed.`); return false; }
    const keep = (these) => { setWatched(these); redraw(); };
    keep(calls);
    tell(calls.length ? `Watching for ${calls.join(', ')}` : 'Watching for no call sign', () => keep(list));
  }, { maxLength: MOST * 14, autocapitalize: 'characters', placeholder: 'K1ABC, VK9*' }), 'Call signs I watch for');
}
/** Whether to offer it beside something else, and switching it on from there. */
export const canNotify = (kind) => !wants(kind) && 'Notification' in window && Notification.permission !== 'denied';
export const notifyOf = (kind) => set(kind, true);
function keepCall(v) { store.call = v; save(); redraw(); }
async function set(kind, on) {
  if (on && kind === 'call' && !store.call) { document.querySelector('#set [aria-label="Your call sign"]')?.focus(); return toast('Say what your call sign is first.'); }
  if (on && kind === 'watch' && !watched().length) { document.querySelector('#set [aria-label="Call signs I watch for"]')?.focus(); return toast('Say which call signs to watch for first.'); }
  if (on && !await allowed()) return;
  const keep = (v) => { store.notify = { ...store.notify, [kind]: v }; save(); redraw(); };
  keep(on);
  tell(`${KINDS[kind][0]}: ${on ? 'on' : 'off'}`, () => keep(!on));
}
async function allowed() {
  if (!('Notification' in window)) return toast('This browser can\'t show notifications from here.');
  const answer = Notification.permission === 'default' ? await Notification.requestPermission() : Notification.permission;
  if (answer === 'granted') {
    // Some browsers, mostly on phones, allow them and then refuse to show any.
    try { if (!Object.keys(KINDS).some(wants)) new Notification('Notifications are on', { tag: 'cqusdr-on' }); return true; } catch { return toast('This browser can\'t show notifications from a page.'); }
  }
  toast('This browser doesn\'t allow notifications from this page. You can change that in its settings for this site.');
  return false;
}
function show(kind, title, body) {
  if (!wants(kind) || !('Notification' in window) || Notification.permission !== 'granted' || document.hasFocus()) return;
  try {
    // One of each kind at a time: a newer one takes its place.
    const note = new Notification(title, { body: body.slice(0, 200), tag: `cqusdr-${kind}` });
    note.onclick = () => { window.focus(); note.close(); };
  } catch { /* some phones allow them only to installed pages */ }
}

onWarning((words) => show('storm', 'Storm alert', words));
onNews((item) => show('picture', item.payload.text, `Received on ${mhz(item.freq_hz / 1000)} MHz by ${station.name}`));

const calledAt = new Map(); // what was found -> when it was told
onRead((words, f) => {
  if (document.hasFocus()) return;
  for (const [kind, calls] of [['call', store.call ? [store.call] : []], ['watch', wants('watch') ? watched() : []]]) {
    const call = wants(kind) && findCall(words, calls), key = `${kind} ${call}`;
    if (!call || Date.now() - calledAt.get(key) < AGAIN) continue;
    calledAt.delete(key);
    calledAt.set(key, Date.now());
    if (calledAt.size > MOST * 2) calledAt.delete(calledAt.keys().next().value);
    show(kind, `${call} was heard`, `${words} on ${mhz(f)} MHz`);
  }
});

let seen = new Map(), onBand = null; // bookmark -> { count, heardAt, toldAt }
/** Called with each new list of signals, about once a second. */
export function watchMarks() {
  if (!wants('mark') || !station.band) { seen = new Map(); onBand = null; return; }
  if (onBand !== station.band.id) { seen = new Map(); onBand = station.band.id; }
  const time = Date.now(), now = signalsAt(live()), { lo, hi } = station.band;
  for (const m of allMarks()) {
    if (m.f < lo || m.f > hi) continue;
    const key = `${m.f} ${m.mode}`, one = seen.get(key);
    const on = now.some((s) => Math.abs(s.f - m.f) < .3 || m.f >= s.lo && m.f <= s.hi);
    // What is on already when we begin to look is not news.
    if (!one) { seen.set(key, { count: 0, heardAt: on ? time : 0, toldAt: 0, fresh: false }); continue; }
    if (!on) { one.count = 0; continue; }
    if (!one.count && time - one.heardAt > QUIET) one.fresh = true;
    one.count++;
    one.heardAt = time;
    if (!one.fresh || one.count < SURE) continue;
    one.fresh = false;
    if (time - one.toldAt < AGAIN) continue;
    one.toldAt = time;
    show('mark', `${m.n} is on`, `${mhz(m.f)} MHz, ${m.mode}`);
  }
}
