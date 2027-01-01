// Which decoders read conversations, what each is called in Conversations, and how much of the band one signal takes.
// Beacons, aircraft, ships and the like are none, and have no place there.
import { nameOf } from './heard.js';

export const VOICE = 'Voice', MORSE = 'Morse';
/** The beginning of a decoder's name, its family, the hertz a trace of one shows, and the kilohertz within which it is the same signal. */
const KNOWN: [begins: RegExp, family: string, wide: Hz, near: Khz][] = [
  [/^(morse|cwskim)$/, MORSE, 200, .05], [/^q?psk/, 'PSK', 120, .035], [/^rtty(?!m)/, 'RTTY', 480, .1],
  [/^ft8$/, 'FT8', 120, .01], [/^ft4$/, 'FT4', 160, .01], [/^js8$/, 'JS8', 120, .01],
  [/^(olivia|contestia)/, 'Olivia', 650, .12], [/^mfsk/, 'MFSK', 450, .1], [/^domino/, 'DominoEX', 500, .1],
  [/^jt65$/, 'JT65', 240, .01], [/^jt9$/, 'JT9', 60, .01], [/^fst4$/, 'FST4', 60, .01], [/^q65$/, 'Q65', 240, .01], [/^msk144$/, 'MSK144', 2600, .3],
  [/^thor/, 'THOR', 500, .1], [/^mt63/, 'MT63', 1200, .3], [/^throb/, 'Throb', 200, .05], [/^hell/, 'Hellschreiber', 400, .1], [/^other-/, 'Other', 800, .1],
];
/** In the order of their buttons. */
export const FAMILIES: string[] = [VOICE, ...KNOWN.map(([, name]) => name)];
/** Seconds of a time slot. In these a row is one station, as all of them share a few kilohertz. */
const SLOTS: Record<string, number> = { FT8: 15, FT4: 7.5, JS8: 15, JT65: 60, JT9: 60, FST4: 60, Q65: 60, MSK144: 15 };
/** Kilohertz from the lowest tone, which is what a decoder tells, to the middle. */
const MIDDLE: Record<string, Khz> = { FT8: .022, JS8: .022, FT4: .035, JT65: .09, Q65: .09 };

const kindOf = (decoder: string) => KNOWN.find(([begins]) => begins.test(decoder));
/** The family of a decoder, or null for what is no conversation. */
export const familyOf = (decoder: string | null | undefined): string | null => kindOf(decoder ?? '')?.[1] ?? null;
export const slotOf = (family: string): number => SLOTS[family] ?? 0;
export const middleOf = (family: string): Khz => MIDDLE[family] ?? 0;
export const nearOf = (decoder: string): Khz => /^q?psk(63|125)/.test(decoder) ? .07 : kindOf(decoder)?.[3] ?? .05;
/** Hertz, of those that take more or less than the others of their family. */
const WIDE: Record<string, Hz> = { psk63: 200, qpsk63: 200, psk63skim: 200, rtty450: 800, mfsk32: 800, dominoex22: 700, thor22: 700, throb4: 250, throbx4: 250, hellfm105: 250, hell80: 900 };
/** Hertz. Olivia and Contestia say in their names how wide they are, as in olivia8_250. */
export function wideOf(decoder: string): Hz {
  const own = /^(olivia|contestia)/.test(decoder) && +(decoder.match(/(125|250|500|1000|2000)$/)?.[1] ?? 0);
  if (own) return own * 1.3;
  const fast = +(decoder.match(/^q?psk(125|250|500)/)?.[1] ?? 0) * 2.8 || +(decoder.match(/^mt63_(\d+)/)?.[1] ?? 0) * 1.2;
  if (fast) return fast;
  return WIDE[decoder] ?? kindOf(decoder)?.[2] ?? 300;
}
/** What RSID calls a mode, by the name of the decoder that reads it or would read it if there were one. */
const announced = new Map<string, string>();
/** MT63 is read however long it was spread in time, so RSID says more than has to be known. */
const SPREAD = / (very short|short|long) interleave$/i;
const SAME_AS: Record<string, string> = { rtty45: 'rtty', jt65a: 'jt65', jt65b: 'jt65', jt65c: 'jt65' };
/** The decoder for a mode that somebody announced, as in Olivia 8/250. Null if what follows is no conversation in letters. */
export function announcedAs(name: string): string | null {
  if (/^(voice|call sign|fax|sstv|dtmf|packet)/i.test(name)) return null;
  const bare = name.replace(SPREAD, '').toLowerCase().replace('mt63-', 'mt63_').replace(/^bpsk/, 'psk').replace(/^(.*)hell/, 'hell$1').replace(/ /g, '').replace(/\//g, '_'), id = SAME_AS[bare] ?? (kindOf(bare) ? bare : `other-${bare}`);
  announced.set(id, name);
  return id;
}
const PLAIN: Record<string, string> = { morse: 'Morse', cwskim: 'Morse', pskskim: 'PSK31', psk63skim: 'PSK63', psk125: 'PSK125', psk125skim: 'PSK125', rttyskim: 'RTTY' };
const WORDS: Record<string, string> = { olivia: 'Olivia', contestia: 'Contestia', dominoex: 'DominoEX' };
/** The mode of one signal, as somebody on the air would say it. */
export function modeName(decoder: string): string {
  const name = PLAIN[decoder] ?? nameOf(decoder);
  if (name !== decoder) return name;
  const said = announced.get(decoder);
  if (said != null) return said;
  const [, first = decoder, rest = ''] = decoder.match(/^([a-z]+)[-_]?(.*)$/) ?? [];
  const word = WORDS[first] ?? first.toUpperCase();
  return rest ? `${word}${/^[a-z]+\d+$/.test(decoder) && word === first.toUpperCase() ? '' : ' '}${rest.replace(/[-_]/g, '/')}` : word;
}
