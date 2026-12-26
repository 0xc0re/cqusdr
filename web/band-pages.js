// A band: where it is and what it opens with, and one level deeper what few ever need.
import { heardOn, isMissing } from './overview.js';
import { about, allRadios, bandOf, editBand, isHere, many, near, radioWith, reach } from './radio-store.js';
import { gainRow, placeFor } from './radio-pages.js';
import { RATES } from './radio-finder.js';
import { act, field, flip, labeled, lead, leavePage, openPage, pick, row, way } from './settings-kit.js';
import { noProgram, onHere } from './decode-page.js';
import { mhz, toast } from './util.js';

const MODES = ['usb', 'lsb', 'cw', 'am', 'sam', 'fm', 'wfm'], RECORDS = ['usb', 'lsb', 'am', 'sam', 'fm'], MOST_RECORDERS = 8;
/** Every launch site has its own frequency, so the owner has to say which. */
const BALLOONS = { rs41: 'RS41', dfm: 'DFM', m10: 'M10', m20: 'M20', mts01: 'MTS01' };
const upper = (all) => all.map((q) => [q, q.toUpperCase()]);
/** What people talk in here. */
const voice = (b) => b.high_hz < 10e6 ? 'lsb' : b.low_hz < 30e6 ? 'usb' : 'fm';
const middle = (b, step = 1000) => Math.round((b.low_hz + b.high_hz) / 2 / step) * step;
/** Whether a frequency is on this band, or a message and no. */
function inside(b, hz) {
  if (hz >= b.low_hz && hz <= b.high_hz) return true;
  toast(`${b.name} goes from ${near(b.low_hz)} to ${near(b.high_hz)} MHz.`);
  return false;
}
/** Other edges: what lies outside of them goes. The server names the parts again. */
function refit(b, lo, hi) {
  const isIn = (hz) => hz >= lo && hz <= hi;
  if (lo !== b.low_hz || hi !== b.high_hz) b.segments = [];
  b.low_hz = lo;
  b.high_hz = hi;
  b.background = b.background.filter(([, hz]) => isIn(hz));
  if (b.recorders) b.recorders = b.recorders.filter(([hz]) => isIn(hz));
  if (b.opens_with && !isIn(b.opens_with[0])) delete b.opens_with;
}
/** After a new center or sample rate, show everything the radio hears there. */
const everything = (b) => refit(b, Math.max(1000, Math.ceil((b.center_hz - reach(b.rate)) / 1000) * 1000), Math.floor((b.center_hz + reach(b.rate)) / 1000) * 1000);

/** `which` edge goes to `hz`. The other one comes along if it would lie on the wrong side of it. */
function edge(r, b, which, hz) {
  if (!(hz > 0)) { toast('That is no frequency.'); return false; }
  const wide = b.high_hz - b.low_hz;
  let [lo, hi] = which === 'from' ? [hz, b.high_hz] : [b.low_hz, hz];
  if (hi <= lo) [lo, hi] = which === 'from' ? [hz, hz + wide] : [Math.max(1000, hz - wide), hz];
  const fits = lo >= b.center_hz - b.rate / 2 && hi <= b.center_hz + b.rate / 2, place = fits ? {} : placeFor(r.kind, lo, hi);
  if (!place) return false;
  editBand(b.id, `${b.name}: ${near(lo)} to ${near(hi)} MHz`, (o) => { Object.assign(o, place); refit(o, lo, hi); });
  return true;
}

export function bandPage(id) {
  const b = bandOf(id), r = radioWith(id);
  if (!b) return null;
  const list = r.bands, at = list.indexOf(b), edit = (words, fn) => editBand(id, words, fn);
  const swap = (to) => edit(`${b.name} is ${to < at ? 'further up' : 'further down'} now.`, (o, q) => { q.bands.splice(at, 1); q.bands.splice(to, 0, o); });
  const opens = [pick([['auto', 'The strongest signals'], ['own', 'A frequency']], b.opens_with ? 'own' : 'auto', (v) => edit(v === 'own' ? 'Choose the frequency beside it.' : 'It opens with the strongest signals.', (o) => { if (v === 'own') o.opens_with = [middle(o), voice(o)]; else delete o.opens_with; }))];
  if (b.opens_with) {
    const now = (hz, mode) => edit(`It opens on ${near(hz)} MHz, ${mode.toUpperCase()}.`, (o) => { o.opens_with = [hz, mode]; }), [hz, mode] = b.opens_with;
    opens.push(labeled(field(mhz(hz / 1000), (v) => inside(b, Math.round(v * 1e6)) && void now(Math.round(v * 1e6), mode), { numeric: true, className: 'short' }), 'Opens at, in MHz'),
      labeled(pick(upper(MODES), mode, (v) => now(hz, v)), 'Opens in this mode'));
  }
  const balloons = b.background.filter(([d]) => BALLOONS[d]).length, recorders = b.recorders?.length ?? 0, usual = b.gain == null && Math.abs(b.center_hz - (b.low_hz + b.high_hz) / 2) <= 1000;
  return [...(isHere(r, b) ? [lead('The radio is here now.')] : []),
    row('Name', 'On the button everyone sees', field(b.name, (v) => v ? void edit(`It is called ${v} now.`, (o) => { o.name = v; }) : false)),
    row('From', 'MHz', field(near(b.low_hz), (v) => edge(r, b, 'from', Math.round(v * 1e6)), { numeric: true, className: 'short' })),
    row('To', 'MHz', field(near(b.high_hz), (v) => edge(r, b, 'to', Math.round(v * 1e6)), { numeric: true, className: 'short' })),
    row('Opens with', 'What someone hears who has never been here', ...opens),
    row('Only for me', 'Visitors don\'t see it. While the radio is here they can still listen.', flip(b.owner_only, (v) => edit(`${b.name} is ${v ? 'only for you' : 'for everyone'} now.`, (o) => { o.owner_only = v; }))),
    way('Always decode', onHere(b).join(', ') || 'Nothing', '', () => openPage('decode', id)),
    way('Record what is said', 'Only you can hear it', recorders ? String(recorders) : 'Off', () => openPage('recorders', id)),
    ...(hasBalloons(b) ? [way('Weather balloons', 'On the frequency your nearest launch site uses', balloons ? String(balloons) : 'Off', () => openPage('balloons', id))] : []),
    way('Sample rate, center and gain', 'Chosen to fit; seldom needed', usual ? 'Automatic' : 'Set by hand', () => openPage('fine', id)),
    ...(list.length > 1 ? [row('Place in the list', `${at + 1} of ${list.length}`, labeled(act('Up', () => swap(at - 1), at === 0), 'Move up'), labeled(act('Down', () => swap(at + 1), at === list.length - 1), 'Move down'))] : []),
    row('Remove this band', r.on && list.length === 1 ? 'A radio that is on needs one.' : '', act('Remove', () => { leavePage(); edit(`${b.name} is removed.`, (o, q) => { q.bands.splice(q.bands.indexOf(o), 1); if (q.rest) q.rest = q.rest.filter(([, to]) => to !== id); }); }, r.on && list.length === 1))];
}
const hasBalloons = (b) => b.low_hz < 406e6 && b.high_hz > 400e6 || b.low_hz < 1700e6 && b.high_hz > 1660e6 || b.background.some(([d]) => BALLOONS[d]);

export function finePage(id) {
  const b = bandOf(id), r = radioWith(id);
  if (!b) return null;
  // Radios that are on share the memory by the highest sample rate of each.
  const { rate } = b, most = (o) => Math.max(...o.bands.map((q) => q.rate), 1), all = allRadios().filter((o) => o.on || o === r).reduce((sum, o) => sum + most(o), 0), minutes = about().history_bytes * most(r) / all / (rate * 4) / 60, side = reach(rate);
  const rates = [...new Set([...RATES[r.kind], rate])].sort((a, c) => a - c).map((q) => [q, many(q)]), edit = (words, fn) => editBand(id, words, fn);
  return [
    row('Sample rate', `Hears ${near(b.center_hz - side)} to ${near(b.center_hz + side)} MHz. The time machine reaches back ${minutes < 1.5 ? `${Math.round(minutes * 60)} seconds` : `about ${Math.round(minutes)} minutes`}; twice the rate, half the time.`, pick(rates, rate, (v) => edit(`Sample rate: ${many(+v)}`, (o) => { o.rate = +v; everything(o); }))),
    row('Center', 'In MHz. Move it if something in the middle disturbs you.', field(near(b.center_hz), (v) => { if (!(v > 0)) return false; edit(`Center: ${v} MHz`, (o) => { o.center_hz = Math.round(v * 1e6); everything(o); }); }, { numeric: true, className: 'short' })),
    gainRow('Only if this band needs something else', b, 'The same as the radio', (v) => edit(v == null ? 'Gain: the same as the radio' : `Gain: ${v}`, (o) => { if (v == null) delete o.gain; else o.gain = v; }))];
}

export function recordersPage(id) {
  const b = bandOf(id);
  if (!b) return null;
  const all = b.recorders ?? [], save = (list, words) => editBand(id, words, (o) => { o.recorders = list; }), put = (i, one) => save(all.map((o, k) => k === i ? one : o), `Records at ${near(one[0])} MHz.`);
  return [lead('Each transmission of more than two seconds goes to the gallery. Only you can hear them. Check whether the law where you live lets you keep what others say.'),
    ...all.map(([hz, mode], i) => row('Record at', 'In MHz', labeled(field(mhz(hz / 1000), (v) => inside(b, Math.round(v * 1e6)) && void put(i, [Math.round(v * 1e6), mode]), { numeric: true, className: 'short' }), 'Record at, in MHz'),
      labeled(pick(upper(RECORDS), mode, (v) => put(i, [hz, v])), 'Record in this mode'), labeled(act('×', () => save(all.filter((_, k) => k !== i), 'The recorder is removed.')), 'Remove this recorder'))),
    row(all.length ? 'Another frequency' : 'A frequency to record', `Up to ${MOST_RECORDERS} on each band`, act('Add a recorder', () => save([...all, [middle(b), voice(b)]], 'A recorder is added. Say on which frequency.'), all.length >= MOST_RECORDERS))];
}

export function balloonsPage(id) {
  const b = bandOf(id);
  if (!b) return null;
  const all = b.background.filter(([d]) => BALLOONS[d]), rest = b.background.filter(([d]) => !BALLOONS[d]);
  const save = (list, words) => editBand(id, words, (o) => { o.background = [...rest, ...list]; }), put = (i, one) => save(all.map((o, k) => k === i ? one : o), `Listens for ${BALLOONS[one[0]]} at ${near(one[1])} MHz.`);
  return [lead('They fly for about two hours, mostly around noon and midnight UTC.'),
    ...all.flatMap(([kind, hz], i) => [row('Balloon', isMissing(kind) ? 'Its program isn\'t on this computer' : heardOn(id, kind) || 'Kind, and frequency in MHz', labeled(pick(Object.entries(BALLOONS), kind, (v) => put(i, [v, hz])), 'Kind of balloon'),
      labeled(field(near(hz), (v) => inside(b, Math.round(v * 1e6)) && void put(i, [kind, Math.round(v * 1e6)]), { numeric: true, className: 'short' }), 'Frequency in MHz'),
      labeled(act('×', () => save(all.filter((_, k) => k !== i), 'The balloon is removed.')), 'Remove this balloon')), ...(isMissing(kind) ? noProgram(kind) : [])]),
    row(all.length ? 'Another balloon' : 'A balloon to listen for', 'Any kind, on any frequency of this band', act('Add a balloon', () => save([...all, ['rs41', middle(b, 1e4)]], 'A balloon is added. Say on which frequency.'), b.background.length >= 24))];
}
