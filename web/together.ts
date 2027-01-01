// Radios and bands that were changed in two places: what was changed here goes on top of what was saved
// elsewhere, by ids. Where both changed the same thing, or it can't be told, the owner is asked.

import { keysOf, isThing } from './util.js';
import type { BandProfile, Hz, Radio } from './protocol-types.js';

/** What a question is about: a radio, or one of its bands. */
type Where = { radio: Radio, band?: BandProfile };
type About = Partial<Where> & { field: string };
/** Something both changed: its key, what it is about, and the two answers. */
export type Question = About & { key: string, mine: unknown, theirs: unknown };
type Known = { id: string };

const isEmpty = (v: unknown): boolean => v == null || Array.isArray(v) && !v.length;
/** The same words for the same thing: in whatever order its parts are, and whether an empty one is there or not. */
function plain(v: unknown): string {
  if (isEmpty(v)) return '';
  if (Array.isArray(v)) return `[${v.map(plain)}]`;
  if (isThing(v)) return `{${Object.keys(v).filter((k) => !isEmpty(v[k])).sort().map((k) => `${JSON.stringify(k)}:${plain(v[k])}`)}}`;
  return JSON.stringify(v);
}
export const alike = (a: unknown, b: unknown): boolean => plain(a) === plain(b);
const has = (all: unknown[], one: unknown): boolean => all.some((o) => alike(o, one));
/** What was done to a list to make `to` from `from`, done to `all`: what went goes, and what came is after what
 *  it follows there. The rest is no concern of it. */
export function likewise<T>(from: T[], to: T[], all: T[]): T[] {
  const out = all.filter((o) => has(to, o) || !has(from, o));
  to.forEach((one, i) => {
    if (has(from, one) || has(out, one)) return;
    const before = to.slice(0, i).findLast((o) => has(out, o));
    out.splice(before === undefined ? 0 : out.findIndex((o) => alike(o, before)) + 1, 0, one);
  });
  return out;
}
const copy = <T>(v: T): T => v === undefined ? v : JSON.parse(JSON.stringify(v)) as T; // radios and all parts of them are plain data

/** Where a band is. One of these from here and another from there would be a place nobody chose. The names
 *  of its parts go with them, and the server gives those. */
const PLACE = ['low_hz', 'high_hz', 'center_hz', 'rate'] as const;
const LISTS = ['rest', 'recorders'];
const listOf = (v: unknown): unknown[] => Array.isArray(v) ? v : [];
const kinds = (list: BandProfile['background']): string[] => [...new Set((list ?? []).map(([id]) => id))];
const of = (list: BandProfile['background'], id: string): BandProfile['background'] => (list ?? []).filter(([other]) => other === id);

/** `mine` and `theirs` both come from `was`; all are lists of radios. `choice` says for a question's key
 *  'mine', 'theirs' or nothing yet. Gives the radios together and the questions that are left:
 *  their key, what they are about, and the two answers. */
export function together(was: Radio[], mine: Radio[], theirs: Radio[], choice: (key: string) => 'mine' | 'theirs' | undefined = () => undefined): { radios: Radio[], asks: Question[] } {
  const asks: Question[] = [];
  mine = renamed(was, copy(mine), theirs);
  /** Three versions of one thing become one. */
  const settle = <T>(key: string, about: About, a: T, m: T, t: T): T => {
    if (alike(m, t) || alike(m, a)) return t;
    if (alike(t, a)) return m;
    // Of two who change a list of times or frequencies both get their way.
    if (LISTS.includes(about.field)) return likewise(listOf(a), listOf(m), listOf(t)) as T; // both are lists
    // The answer is about these two, and not about what may be saved elsewhere after it.
    const whole = `${key} ${plain(m)} ${plain(t)}`, chosen = choice(whole);
    if (!chosen) asks.push({ key: whole, mine: copy(m), theirs: copy(t), ...about });
    return chosen === 'mine' ? m : t;
  };
  const put = <T extends object, K extends keyof T>(one: T, field: K, value: T[K] | undefined): void => { if (value === undefined) delete one[field]; else one[field] = copy(value); };

  const band = (key: string, about: Where, a: BandProfile, m: BandProfile, t: BandProfile): BandProfile => {
    const asked = asks.length, one = copy(t), field = <T>(name: string, ...three: [a: T, m: T, t: T]): T => settle(`${key}/${name}`, { ...about, field: name }, ...three);
    const picked = (b: BandProfile): Record<string, number> => Object.fromEntries(PLACE.map((k) => [k, b[k]])), place = field('place', picked(a), picked(m), picked(t));
    for (const k of PLACE) put(one, k, place[k]);
    put(one, 'segments', (alike(place, picked(t)) ? t : m).segments);
    // As a whole where only one of them changed it, so that its order stays.
    one.background = alike(a.background, t.background) ? copy(m.background) : alike(a.background, m.background) ? t.background : [...new Set([t, m, a].flatMap((b) => kinds(b.background)))].flatMap((id) => field(`background ${id}`, of(a.background, id), of(m.background, id), of(t.background, id)));
    for (const k of new Set([a, m, t].flatMap((o) => keysOf(o)))) {
      if (!['id', 'background', 'segments', ...PLACE].includes(k)) put(one, k, field(k, a[k], m[k], t[k]));
    }
    // What one of them put on a frequency may lie outside of where the other moved the band.
    if (asks.length > asked || alike(one, m) || alike(one, t)) return one;
    const inside = (hz: Hz): boolean => hz >= one.low_hz && hz <= one.high_hz;
    if ([...one.background.map(([, hz]) => hz), ...(one.recorders ?? []).map(([hz]) => hz), ...(one.opens_with ? [one.opens_with[0]] : [])].every(inside)) return one;
    return copy(settle(`${key}/whole`, { ...about, field: 'whole' }, a, m, t));
  };
  const radio = (key: string, about: Where, a: Radio, m: Radio, t: Radio): Radio => {
    const one = copy(t);
    for (const k of new Set([a, m, t].flatMap((o) => keysOf(o)))) {
      if (k !== 'id' && k !== 'bands') put(one, k, settle(`${key}/${k}`, { ...about, field: k }, a[k], m[k], t[k]));
    }
    one.bands = list(`${key}/bands`, { ...about, field: 'order' }, a.bands, m.bands, t.bands, (b) => ({ radio: about.radio, band: b }), band);
    // A plan can't lead to a band that is gone.
    if (one.rest) one.rest = one.rest.filter(([, id]) => one.bands.some((b) => b.id === id));
    return one;
  };
  const list = <T extends Known>(key: string, about: About, a: T[], m: T[], t: T[], name: (one: T) => Where, join: (key: string, about: Where, a: T, m: T, t: T) => T): T[] => {
    const by = (all: T[]) => new Map(all.map((o) => [o.id, o])), old = by(a), here = by(m), there = by(t), kept = new Map<string, T>();
    for (const id of new Set([...there.keys(), ...here.keys()])) {
      const [x, y, z] = [old, here, there].map((o) => o.get(id)), at = `${key}/${id}`;
      if (y && z) kept.set(id, x ? join(at, name(x), x, y, z) : copy(z)); // new in both is the same, see below
      else {
        const one = x ? settle(at, { ...name(x), field: 'gone' }, x, y, z) : y ?? z;
        if (one) kept.set(id, copy(one));
      }
    }
    const order = (all: T[]): string[] => all.map((o) => o.id).filter((id) => old.has(id) && here.has(id) && there.has(id));
    const first = alike(settle(`${key}/order`, about, order(a), order(m), order(t)), order(t)) ? t : m, out = first.filter((o) => kept.has(o.id)).map((o) => o.id);
    // What only the other one has goes after what it follows there, and after what is new here in that place.
    const other = first === t ? m : t, known = new Set<string | undefined>(other.map((o) => o.id));
    other.forEach(({ id }, n) => {
      if (!kept.has(id) || out.includes(id)) return;
      let at = out.findIndex((o) => o === other[n - 1]?.id) + 1;
      while (at < out.length && !known.has(out[at])) at++;
      out.splice(at, 0, id);
    });
    return out.map((id) => kept.get(id)!); // nothing else is in `out`
  };
  return { radios: list('radios', { field: 'order' }, was, mine, theirs, (r) => ({ radio: r }), radio), asks };
}

/** Two pages call the first band they add the same. Mine gets another id, unless it is the very same band. */
function renamed(was: Radio[], mine: Radio[], theirs: Radio[]): Radio[] {
  const all = (radios: Radio[]) => radios.flatMap((r) => [r, ...r.bands]), old = new Set(all(was).map((o) => o.id)), there = new Map(all(theirs).map((o) => [o.id, o]));
  const taken = new Set([...old, ...there.keys(), ...all(mine).map((o) => o.id)]);
  for (const one of all(mine)) {
    if (old.has(one.id) || !there.has(one.id) || alike(one, there.get(one.id))) continue;
    let n = 2;
    while (taken.has(`${one.id}-${n}`)) n++;
    const id = `${one.id}-${n}`;
    for (const r of mine) for (const rest of r.rest ?? []) if (rest[1] === one.id) rest[1] = id;
    one.id = id;
    taken.add(id);
  }
  return mine;
}
