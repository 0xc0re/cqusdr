// What somebody means who types a frequency: people write kilohertz as often as megahertz.
import { modeNames, type ModeName } from './modes.js';
import type { Band } from './state.js';

/** What somebody can mean. The mode is there if one was written. */
export type Reading = { f: Khz, mode: ModeName | undefined };
/** What to go by where megahertz are typed: see meant(). */
export type Rules = { bands?: { low_hz: Hz, high_hz: Hz }[], elsewhere?: string, covers?: (hz: Hz) => boolean, near?: Hz };
/** The frequency, or why it can't be told, and whether a unit after it would help. */
export type Meant = { hz: Hz, why?: undefined, unclear?: undefined } | { why: string, hz?: undefined, unclear?: true };
/** A frequency in a message: where in it and how long, and the band it is on. */
export type Mention = Reading & { at: number, length: number, band: Band };

const OTHER_NAMES: Record<string, ModeName | ((f: Khz) => ModeName)> = { MORSE: 'CW', SSB: (f) => f < 10_000 && !(f >= 5300 && f < 5410) ? 'LSB' : 'USB' };
const UNITS: Record<string, number> = { khz: 1, mhz: 1e3, ghz: 1e6 };
/** The frequencies in kilohertz that somebody can mean: "7200", "7.2", "7,2 MHz", "3,860.5", and with a
 *  mode after it "3885 am". */
export function readings(words: string): Reading[] {
  const [, number, unit, name] = /^([\d.,]{1,20})\s*(khz|mhz|ghz)?\s*(\p{L}[\p{L}\d ,-]*)?$/iu.exec(words.trim()) ?? [];
  if (!number) return [];
  // A comma before three digits only makes a long number easier to read where a point follows, or in kilohertz.
  const plain = /^\d{1,3}(,\d{3})+\.\d+$/.test(number) || /^khz$/i.test(unit ?? '') && /^[1-9]\d{0,2}(,\d{3})+$/.test(number) ? number.replaceAll(',', '') : number.replace(',', '.');
  if (!/^\d{1,9}(\.\d{1,9})?$/.test(plain)) return [];
  const called = name?.trim().toUpperCase(), other = OTHER_NAMES[called ?? ''], known = modeNames.find((m) => m.toUpperCase() === called);
  if (called && !known && !other) return [];
  const n = +plain, all = unit ? [n * (UNITS[unit.toLowerCase()] ?? 1)] : [n, n * 1e3];
  return all.filter((f) => f > 0).map((f) => Math.round(f * 1e5) / 1e5).map((f) => ({ f, mode: known ?? (typeof other === 'function' ? other(f) : other) }));
}

const HARDLY = 1000; // megahertz: from here on a number is more likely kilohertz
const words = (hz: Hz): string => `${+(hz / 1e6).toFixed(5)} MHz`;
/** What was typed where megahertz are expected, as `{ hz }`, or `{ why }` there is no telling, for people to read.
 *  Without a unit it is what lies on one of the `bands`, or what `covers` says can be received, or what is near
 *  the frequency `near`, if that is only one of the two. With `elsewhere` it has to be on one of the bands, and
 *  those are the words if it isn't. */
export function meant(typed: string, { bands = [], elsewhere, covers = () => true, near }: Rules = {}): Meant {
  const all = readings(typed).filter((r) => !r.mode).map((r) => Math.round(r.f * 1e3)).filter((hz) => hz > 0), inMhz = all.at(-1);
  if (inMhz == null) return { why: 'That is no frequency. Write it like 7.2 or 7200.' };
  const only = (fits: (hz: Hz) => unknown): Meant | null => { const [one, more] = all.filter(fits); return one != null && more == null ? { hz: one } : null; };
  const isOn = (hz: Hz) => bands.some((b) => hz >= b.low_hz && hz <= b.high_hz), here = only(isOn);
  if (here) return here;
  // A band that begins next to nothing has both, and then it is megahertz, as the field says.
  if (elsewhere) return isOn(inMhz) ? { hz: inMhz } : { why: elsewhere };
  const isUsual = inMhz < HARDLY * 1e6, both = all.map(words).join(' or ');
  if (!all.some(covers)) return { why: `The radio can't receive ${isUsual ? words(inMhz) : both}.` };
  if (all.length === 1) return { hz: inMhz };
  return only(covers) ?? only((hz) => near && hz <= near * 2 && hz >= near / 2) ?? (isUsual ? { hz: inMhz }
    : { why: `That can be ${both}. Write kHz or MHz after it.`, unclear: true });
}

// ---------- in what somebody writes ----------
// "at 1900 UTC" and "7200 miles" are no frequencies, and neither are 7.15 and 28.12, which can be a time and a date.
const OTHER_THINGS = new Set(('hz db dbm dbi dbd w watt watts kw mw v kv mv volt volts a ma ah mah k km m meter meters metre metres cm mm ft feet mi mile miles h hr hrs hour hours min mins minute minutes '
  + 's sec secs second seconds ms z utc gmt est edt cst cdt mst mdt pst pdt bst cet cest local baud bps ohm ohms people listeners year years usd eur dollars euros').split(' '));
const PLAIN = /^(\d{4,9}([.,]\d{1,2})?|\d{1,3}[.,]\d{3,6}|\d{1,3},\d{3}\.\d{1,3})$/;
const LONGEST_NUMBER = 14, LONGEST_MESSAGE = 400;
/** A mode as people write it behind a frequency. The names that are words, such as "Ships", are more likely just that. */
const isMode = (word: string): boolean => { const w = word.toUpperCase(); return w in OTHER_NAMES || modeNames.some((m) => m.toUpperCase() === w && /^[^a-z]*$/.test(m.replace('D-Star', ''))); };
/** The frequencies in a message that lie on one of `bands`, the first of them before the others: where in it, how
 *  long, the frequency, the mode if one is written after it, and the band. It looks at each letter only a few times,
 *  whatever a stranger wrote. */
export function mentioned(message: string, bands: Band[]): Mention[] {
  const words = message.slice(0, LONGEST_MESSAGE), out: Mention[] = [];
  for (const m of words.matchAll(/\d[\d.,]*/g)) {
    if (m[0].length > LONGEST_NUMBER + 3 || /[\p{L}\p{N}.,$€£#:/+@=_-]/u.test(words[m.index - 1] ?? ' ')) continue;
    const number = m[0].replace(/[.,]{1,3}$/, ''), end = m.index + number.length, rest = words.slice(end, end + 40);
    const [found = '', gap, word = ''] = /^(\s?)(\p{L}[\p{L}\d-]{0,15})?/u.exec(rest) ?? [], isUnit = /^[kmg]hz$/i.test(word);
    if (number.length > LONGEST_NUMBER || /^\s?[%°]|^[\d:/+$€£@=_-]/.test(rest)) continue;
    const next = isUnit ? /^\s(\p{L}[\p{L}\d-]{0,15})/u.exec(rest.slice(found.length)) : word && [found, word];
    const mode = next && isMode(next[1] ?? '') ? next[1] ?? '' : '';
    if (word && !isUnit && !mode && (!gap || OTHER_THINGS.has(word.toLowerCase()))) continue;
    // "10 AM" and "7.30 am" are times.
    const isTime = /^am$/i.test(mode) && /^\d{1,2}([.,]\d\d)?$/.test(number);
    if (!isUnit && !(mode ? !isTime && /[.,]\d|\d{3}/.test(number) : PLAIN.test(number))) continue;
    const all = readings([number, isUnit && word, mode].filter(Boolean).join(' '));
    for (const band of bands) {
      const r = all.find(({ f }) => f >= band.lo && f <= band.hi);
      if (!r) continue;
      out.push({ at: m.index, length: number.length + (isUnit ? found.length : 0) + (mode && next ? next[0]?.length ?? 0 : 0), f: r.f, mode: r.mode, band });
      break;
    }
  }
  return out;
}
