// Where a radio goes when nobody listens: one choice, and below it a plan of times and bands.
import { about, editRadio, radioOf } from './radio-store.js';
import { act, field, labeled, openPage, pick, redraw, row, way } from './settings-kit.js';
import { toast } from './util.js';
import type { Daylight, Radio, RestTime } from './protocol-types.js';

/** From when on it is on which band. */
type Rest = [when: RestTime, band: string];

/** Times are kept in UTC and shown in the owner's own. */
const local = (minute: number): string => { const m = (minute - new Date().getTimezoneOffset() + 1440) % 1440; return `${String(Math.floor(m / 60)).padStart(2, '0')}:${String(m % 60).padStart(2, '0')}`; };
const CLOCKS = { clock: 'At', rise: 'Sunrise', set: 'Sunset' };
/** Today's minute of a band that begins with the sun, in UTC. */
function today({ sun, offset = 0 }: Daylight): number | null {
  const { sun: now } = about();
  return now?.day === 'usual' ? (now[sun] + offset + 1440) % 1440 : null;
}
function sunWhy(when: Daylight): string {
  const { sun } = about();
  if (!sun) return 'Needs your grid square, on the Station page';
  if (sun.day === 'always_light') return when.sun === 'rise' ? 'The sun doesn\'t set today, so it is day all the time' : 'Not today: the sun doesn\'t set';
  if (sun.day === 'always_dark') return when.sun === 'set' ? 'The sun doesn\'t rise today, so it is night all the time' : 'Not today: the sun doesn\'t rise';
  const { offset = 0 } = when;
  return `Today at ${local(today(when)!) /* it rises and sets today */}. ${offset ? `${Math.abs(offset)} minutes ${offset < 0 ? 'before' : 'after'} the sun ${when.sun === 'rise' ? 'rises' : 'sets'}` : 'Minutes after it, or with a minus before it'}.`;
}
const byClock = ([w]: Rest): number => typeof w === 'number' ? w : 1440 + (w.sun === 'set' ? 1440 : 0) + (w.offset ?? 0);
const same = (a: RestTime, b: RestTime): boolean => typeof a === 'number' || typeof b === 'number' ? a === b : a.sun === b.sun && (a.offset ?? 0) === (b.offset ?? 0);
const sorted = (list: Rest[]): Rest[] => [...list].sort((a, b) => byClock(a) - byClock(b));

/** The band around this frequency, if the radio has one. */
const around = (r: Radio, hz: Hz) => r.bands.find((b) => !b.owner_only && b.low_hz <= hz && b.high_hz >= hz);
/** The plan most people want, if the radio has the bands and it is known when the sun rises. */
function usual(r: Radio): { name: string, rest: Rest[] } | null {
  const day = around(r, 14.074e6), night = around(r, 3.573e6) ?? around(r, 7.074e6);
  return about().sun && day && night ? { name: `${day.name} by day, ${night.name} by night`, rest: [[{ sun: 'rise', offset: 0 }, day.id], [{ sun: 'set', offset: 0 }, night.id]] } : null;
}
const isUsual = (rest: Rest[], one: { rest: Rest[] } | null): boolean => !!one && rest.length === 2 && one.rest.every(([when, band], i) => { const [at, to] = rest[i] ?? []; return at !== undefined && typeof at !== 'number' && same(at, when) && to === band; });

export function restRows(r: Radio): HTMLElement[] {
  const rest = r.rest ?? [], one = usual(r), now = !rest.length ? 'stay' : isUsual(rest, one) ? 'usual' : 'own';
  const choice = row('When nobody listens', rest.length ? 'After five minutes alone' : '', pick([['stay', 'Stays on the last band'], ...(one ? [['usual', one.name] as const] : []), ['own', 'A plan of your own']], now, async (v) => {
    const [first] = r.bands, plan: Rest[] | null = v === 'stay' ? [] : v === 'usual' && one ? one.rest : rest.length || !first ? null : [[720, first.id]];
    const words = v === 'stay' ? 'It stays on the last band.' : v === 'usual' ? `${one?.name}.` : 'Now it has a plan.';
    if (!plan || await editRadio(r.id, words, (o) => { o.rest = plan; }) && v === 'own') openPage('rest', r.id);
  }));
  const names = [...new Set(rest.map(([, id]) => r.bands.find((b) => b.id === id)?.name))];
  return now === 'own' ? [choice, way('Its plan', names.join(', '), '', () => openPage('rest', r.id))] : [choice];
}

export function restPage(id: string): HTMLElement[] | null {
  const r = radioOf(id);
  if (!r) return null;
  const rest = r.rest ?? [], save = (list: Rest[], words = 'The plan is changed.'): void => { editRadio(id, words, (o) => { o.rest = sorted(list); }); };
  /** Another time for this one, unless a band begins then already. */
  const move = (i: number, to: RestTime): boolean => { if (rest.some(([w], k) => k !== i && same(w, to))) { toast('Another band begins at that time.'); redraw(); return false; } save(rest.map((o, k): Rest => k === i ? [to, o[1]] : o)); return true; };
  const free = (at: RestTime, i = -1): RestTime => { while (rest.some(([w], k) => k !== i && same(w, at))) at = typeof at === 'number' ? (at + 60) % 1440 : { ...at, offset: at.offset + 30 }; return at; };
  return [
    row('Add a time', 'After five minutes alone, the radio goes to the band for that time of day. Check the times when the clocks change.', act('Add', () => { const [first] = r.bands; if (first) save([...rest, [free(720), first.id]], 'A time is added.'); }, !r.bands.length || rest.length >= 24)),
    ...rest.map(([when, band], i) => {
      const fixed = typeof when === 'number', gone = labeled(act('×', () => save(rest.filter((_, k) => k !== i), 'The time is removed.')), 'Remove this time');
      const clock = labeled(pick(Object.entries(CLOCKS), fixed ? 'clock' : when.sun, (v) => move(i, free(v === 'clock' ? (fixed ? null : today(when)) ?? 720 : { sun: v === 'set' ? 'set' : 'rise', offset: fixed ? 0 : when.offset ?? 0 }, i))), 'Begins with');
      const time = fixed ? field(local(when), (v) => {
        const [h = NaN, m = NaN] = v.split(':').map(Number);
        return Number.isFinite(h + m) && move(i, (h * 60 + m + new Date().getTimezoneOffset() + 1440) % 1440);
      }, { type: 'time', required: true }) : field(when.offset ?? 0, (v) => {
        if (Math.abs(v) > 360) { toast('Up to 360 minutes before or after.'); return false; }
        return move(i, { sun: when.sun, offset: Math.round(v) });
      }, { type: 'number', numeric: true, min: '-360', max: '360', step: '5', className: 'short' });
      labeled(time, fixed ? 'From' : `Minutes after ${CLOCKS[when.sun].toLowerCase()}`);
      const to = labeled(pick(r.bands.map((b) => [b.id, b.name]), band, (v) => save(rest.map((o, k): Rest => k === i ? [when, v] : o))), 'Go to');
      return row('From', !fixed ? sunWhy(when) : i ? '' : 'Your local time', clock, time, to, gone);
    })];
}
