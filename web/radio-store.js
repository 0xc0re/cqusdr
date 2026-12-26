// The radios and their bands, as the server keeps them. Every change is sent at once, with the revision it
// was made on. If another device saved meanwhile, both are put together; see together.js.
import { ask, kept } from './settings-kit.js';
import { alike, together } from './together.js';

const copy = (o) => JSON.parse(JSON.stringify(o));
const shelf = kept({
  load: () => ask('GET', '/api/radios'),
  part: (reply) => reply?.radios.radios ?? [],
  send: (from, to, reply) => ask('PUT', '/api/radios', { revision: reply.revision, radios: { ...reply.radios, radios: to } }),
});
export const loadRadios = shelf.refresh;
/** Everything else the server says about them: which run, which decoders are usual where, the sun. */
export const about = () => shelf.reply ?? { running: [], dials: [], history_bytes: 0 };
export const allRadios = () => shelf.now;
export const haveRadios = () => !!shelf.reply;
export const radioOf = (id) => shelf.now.find((r) => r.id === id);
export const radioWith = (band) => shelf.now.find((r) => r.bands.some((b) => b.id === band));
export const bandOf = (id) => radioWith(id)?.bands.find((b) => b.id === id);
/** How a radio that is on is doing, if it runs already. */
export const runs = (r) => r.on ? about().running.find((q) => q.id === r.id) : undefined;
export const isHere = (r, b) => runs(r)?.band === b.id;

/** What was changed from `was` to `mine`, done to whatever there is now. Where both changed the same, mine counts. */
const onto = (was, mine) => (all, replaces) => together(was, mine, all, () => { replaces(); return 'mine'; }).radios;
const find = (list, id) => list?.find((o) => o.id === id);
/** Radios with `each` done to the list of them, and to the bands of each. The other lists are for the same radio. */
const lists = (each, all, ...others) => each(all, ...others).map((r) => ({ ...r, bands: each(r.bands, ...others.map((o) => find(o, r.id)?.bands)) }));
/** Takes a change back: `before` and `now` are what the server had, and `was` what this page showed before it. */
function undone(before, now, was) {
  // Something was removed elsewhere and is back by being changed here. Taking that back doesn't remove it again.
  const whole = lists((list, is, mine) => [...list, ...(is ?? []).filter((o) => !find(list, o.id) && find(mine, o.id)).map((o) => find(mine, o.id))], copy(before), copy(now), was);
  // And what was removed here may be back by another hand, which counts then.
  return (all, replaces) => onto(copy(now), lists((list, is, there) => list.map((o) => !find(is, o.id) && find(there, o.id) || o), whole, now, all))(all, replaces);
}
/** `edit` changes a copy of all radios, or returns false for no. */
export async function change(words, edit) {
  const was = copy(shelf.now), mine = copy(was);
  if (edit(mine) === false || alike(was, mine)) return false;
  return shelf.change(onto(was, mine), words, { back: (before, now) => undone(before, now, was) });
}
export const editRadio = (id, words, edit) => change(words, (all) => { const r = all.find((o) => o.id === id); return r ? edit(r, all) : false; });
export const editBand = (id, words, edit) => change(words, (all) => {
  const r = all.find((o) => o.bands.some((b) => b.id === id));
  return r ? edit(r.bands.find((b) => b.id === id), r) : false;
});

/** An id nothing else has, also not what another device adds at the same moment. */
export function newId(name) {
  const [n] = crypto.getRandomValues(new Uint32Array(1)), short = name.toLowerCase().replace(/[^a-z0-9]/g, '').slice(0, 20) || 'band';
  return `${short}-${n.toString(36).slice(0, 5)}`;
}

/** Megahertz without needless zeros. */
export const near = (hz) => String(+(hz / 1e6).toFixed(5));
export const rangeOf = (b) => `${near(b.low_hz)} to ${near(b.high_hz)} MHz`;
/** How far to each side of its center a radio hears well; the server uses the same. */
export const reach = (rate) => rate * (rate <= 500_000 ? .49 : .4);
export const many = (hz) => hz >= 1e6 ? `${+(hz / 1e6).toFixed(3)} million` : `${Math.round(hz / 1000)} thousand`;
