// Notifications from the browser, for those who switch them on. The browser is only asked for
// permission after a click here, and nothing is shown while this page is being used.
import { allMarks } from './bookmarks.js';
import { signalsAt } from './signals.js';
import { live } from './clock.js';
import { save, station, store } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { onNews, onWarning } from './words.js';
import { el, mhz, text, toast } from './util.js';

const KINDS = {
  storm: ['Storm alerts', 'When weather radio warns of something. Only while the radio hears it.'],
  picture: ['Pictures', 'When one has been received and is in the gallery'],
  mark: ['Bookmarks', 'When something is sent on a frequency you saved, or the station did'],
};
const QUIET = 60_000, AGAIN = 10 * 60_000, SURE = 3; // a bookmark has to be quiet this long, waits this long, and is seen this often
const win = side('notify', 'Notifications', 100, 340, 400, () => shutSide(win));
const wants = (kind) => store.notify?.[kind] === true;

export function toggleNotify() { if (win.on) return win.close(); openSide(win); draw(); }
function draw() {
  win.body.replaceChildren(...Object.entries(KINDS).map(([kind, [name, why]]) => {
    const e = el('div', 'opt'), words = el('div'), b = el('button', 'sw');
    words.append(text('b', name), text('small', why));
    b.setAttribute('role', 'switch');
    b.setAttribute('aria-label', name);
    b.setAttribute('aria-checked', wants(kind));
    b.onclick = () => flip(kind);
    e.append(words, b);
    return e;
  }), text('p', 'They come while this page is open, in this browser only.', 'why'));
}
async function flip(kind) {
  if (!wants(kind) && !await allowed()) return;
  store.notify = { ...store.notify, [kind]: !wants(kind) };
  save();
  if (!win.on) return;
  const at = [...win.body.querySelectorAll('.sw')].indexOf(document.activeElement);
  draw();
  win.body.querySelectorAll('.sw')[at]?.focus();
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
