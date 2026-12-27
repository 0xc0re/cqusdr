// What somebody means who types a frequency: people write kilohertz as often as megahertz.
import { MODES } from './modes.js';

const OTHER_NAMES = { MORSE: 'CW', SSB: (f) => f < 10_000 && !(f >= 5300 && f < 5410) ? 'LSB' : 'USB' };
/** The frequencies in kilohertz that somebody can mean: "7200", "7.2", "7,2 MHz", "3,860.5", and with a
 *  mode after it "3885 am". */
export function readings(words) {
  const [, number, unit, name] = /^([\d.,]{1,20})\s*(khz|mhz|ghz)?\s*(\p{L}[\p{L}\d ,-]*)?$/iu.exec(words.trim()) ?? [];
  if (!number) return [];
  // A comma before three digits only makes a long number easier to read where a point follows, or in kilohertz.
  const plain = /^\d{1,3}(,\d{3})+\.\d+$/.test(number) || /^khz$/i.test(unit) && /^[1-9]\d{0,2}(,\d{3})+$/.test(number) ? number.replaceAll(',', '') : number.replace(',', '.');
  if (!/^\d{1,9}(\.\d{1,9})?$/.test(plain)) return [];
  const called = name?.trim().toUpperCase(), other = OTHER_NAMES[called], known = Object.keys(MODES).find((m) => m.toUpperCase() === called);
  if (called && !known && !other) return [];
  const n = +plain, all = unit ? [n * { khz: 1, mhz: 1e3, ghz: 1e6 }[unit.toLowerCase()]] : [n, n * 1e3];
  return all.filter((f) => f > 0).map((f) => Math.round(f * 1e5) / 1e5).map((f) => ({ f, mode: known ?? (typeof other === 'function' ? other(f) : other) }));
}

const HARDLY = 1000; // megahertz: from here on a number is more likely kilohertz
const words = (hz) => `${+(hz / 1e6).toFixed(5)} MHz`;
/** What was typed where megahertz are expected, as `{ hz }`, or `{ why }` there is no telling, for people to read.
 *  Without a unit it is what lies on one of the `bands`, or what `covers` says can be received, or what is near
 *  the frequency `near`, if that is only one of the two. With `elsewhere` it has to be on one of the bands, and
 *  those are the words if it isn't. */
export function meant(typed, { bands = [], elsewhere, covers = () => true, near } = {}) {
  const all = readings(typed).filter((r) => !r.mode).map((r) => Math.round(r.f * 1e3)).filter((hz) => hz > 0), inMhz = all.at(-1);
  if (!all.length) return { why: 'That is no frequency. Write it like 7.2 or 7200.' };
  const only = (fits) => { const left = all.filter(fits); return left.length === 1 ? { hz: left[0] } : null; };
  const isOn = (hz) => bands.some((b) => hz >= b.low_hz && hz <= b.high_hz), here = only(isOn);
  if (here) return here;
  // A band that begins next to nothing has both, and then it is megahertz, as the field says.
  if (elsewhere) return isOn(inMhz) ? { hz: inMhz } : { why: elsewhere };
  const isUsual = inMhz < HARDLY * 1e6, both = all.map(words).join(' or ');
  if (!all.some(covers)) return { why: `The radio can't receive ${isUsual ? words(inMhz) : both}.` };
  if (all.length === 1) return { hz: inMhz };
  return only(covers) ?? only((hz) => near && hz <= near * 2 && hz >= near / 2) ?? (isUsual ? { hz: inMhz }
    : { why: `That can be ${both}. Write kHz or MHz after it.`, unclear: true });
}
