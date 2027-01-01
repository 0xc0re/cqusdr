// Color ramps for the waterfall, from no signal to the strongest. The ids are in saved
// settings, so they stay when a name changes. Turbo is Google's (Apache 2.0); Viridis and
// Inferno come from matplotlib (public domain).
/** Its name, what it is like, and its colors. */
type Ramp = [name: string, why: string, colors: string];
/** Red, green and blue, from 0 to 255. */
export type Rgb = [number, number, number];
const RAMPS: { cqusdr: Ramp, [id: string]: Ramp } = {
  cqusdr: ['cqusdr', 'Deep water, with voices in gold', '03070e 08202f 0f4a5e 1f8a8a 6cc495 e9d56a ffa94a fff4dc'],
  eclipse: ['Eclipse', 'Navy and blue to white, then yellow, orange and dark red', '02041c 06125a 1f7fe8 f4faff ffe92e ff6a1a d40a0a 5c0404'],
  turbo: ['Turbo', 'Dark violet, blue, green, yellow and dark red', '1a1230 4145ab 39a2fc 1bcfd4 61fc6c d1e834 fe9b2d d93806 7a0402'],
  rainbow: ['Rainbow', 'Black, blue, cyan, green, yellow, red, magenta and white', '000000 0010d8 00d8f0 10e020 f8f000 f01000 f020e0 ffffff'],
  gqrx: ['Blue to gold', 'Dark and steel blue, sand, gold, orange and white', '000004 04106e 3a86b8 c8c070 ffd21e ff5a14 ffffff'],
  websdr: ['Violet heat', 'Dark blue, violet, crimson, orange and pale yellow', '000000 0a0a78 6a10a8 d02868 ff9420 fff8b0 ffffff'],
  inferno: ['Inferno', 'Dark, with even steps', '000004 1b0c41 4a0c6b 781c6d a52c60 cf4446 ed6925 fb9b06 f7d13d fcffa4'],
  viridis: ['Viridis', 'Even steps, and clear to color-blind eyes', '1c0424 482878 3e4989 31688e 26828e 1f9e89 35b779 6ece58 b5de2b fde725'],
  green: ['Green screen', 'An old green monitor', '020a04 06331a 0f8a3c 5af07a eaffea'],
  amber: ['Amber', 'An old amber monitor', '0a0602 3a1c04 a85a08 ffb62e fff4d6'],
  gray: ['Gray', 'No color at all', '060606 3a3a3a 8c8c8c dcdcdc ffffff'],
  night: ['Night red', 'Easy on eyes used to the dark', '070101 2c0505 7c0c0a d8301c ffae90'],
};
/** Their ids. */
export const names = Object.keys(RAMPS);
/** For one of `names`. */
export const about = (id: string): { name: string, why: string } => ({ name: RAMPS[id]![0], why: RAMPS[id]![1] }); // which are its keys
/** The ramp's colors as [red, green, blue], evenly spaced. */
export const stops = (id: string): Rgb[] => (Object.hasOwn(RAMPS, id) && RAMPS[id] || RAMPS.cqusdr)[2].split(' ').map((h) => [0, 2, 4].map((i) => parseInt(h.slice(i, i + 2), 16)) as Rgb); // one for each of the three
/** `t` is from 0 to 1. */
export function colorAt(colors: Rgb[], t: number): Rgb {
  const p = Math.min(t, .9999) * (colors.length - 1), i = p | 0;
  return colors[i]!.map((c, k) => Math.round(c + (colors[i + 1]![k]! - c) * (p - i))) as Rgb; // `p` stays below the last, and three give three
}
export const strip = (id: string): string => `linear-gradient(90deg, ${stops(id).map((c) => `rgb(${c})`).join(', ')})`;
