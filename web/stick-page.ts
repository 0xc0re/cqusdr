// What only RTL-SDR sticks have: how they get below 24 MHz, and the bias tee. Rows on the page of a radio.
import { editRadio } from './radio-store.js';
import { flip, frequencyField, labeled, pick, row } from './settings-kit.js';
import type { Radio, Stick } from './protocol-types.js';

const TUNER_FROM: Hz = 24e6;
/** The usual local oscillator of an upconverter. */
const USUAL_OFFSET: Hz = 125e6;
const OFFSETS = { low_hz: 24e6, high_hz: 1700e6 };
type Way = '' | 'v4' | 'direct' | 'up';
const WAYS: [Way, string][] = [['', 'Not at all, the usual stick'], ['v4', 'RTL-SDR Blog V4'], ['direct', 'Direct sampling (Blog V3)'], ['up', 'With an upconverter']];
const WHY: Record<Way, string> = {
  '': 'The tuner of a stick begins at 24 MHz.',
  v4: 'It goes down to about 500 kHz by itself, if the computer with rtl_tcp has librtlsdr 2.0.0 or newer, or 2.0.3 for the V4L. Debian 13 has 2.0.2, Ubuntu 24.04 has 2.0.1, and Debian 12 is too old.',
  direct: 'Below 24 MHz the antenna goes past the tuner, down to about 500 kHz, for sticks wired to the Q input. It needs rtl_tcp. Strong signals also show up mirrored at 14.4 MHz: one at 10 MHz is at 18.8 MHz, too.',
  up: 'Everything below 60 MHz is tuned higher by the frequency of its oscillator. The page shows the real frequencies.',
};
const wayOf = (stick: Stick | undefined): Way => typeof stick === 'object' ? 'up' : stick ?? '';

/** Said beside each gain that this is true of. */
export const NO_GAIN = 'With direct sampling it does nothing below 24 MHz.';
export const isPastTuner = (r: Radio, hz: Hz): boolean => r.stick === 'direct' && hz < TUNER_FROM;

const inMhz = (hz: Hz): string => String(+(hz / 1e6).toFixed(6));
export function stickRows(r: Radio): HTMLElement[] {
  if (r.kind !== 'rtl_sdr') return [];
  const now = wayOf(r.stick), choose = (stick: Stick | undefined, words: string) => editRadio(r.id, words, (o) => { if (stick) o.stick = stick; else delete o.stick; });
  const controls: HTMLElement[] = [pick(WAYS, now, (typed) => {
    const one = WAYS.find(([way]) => way === typed);
    if (one) void choose(one[0] === 'up' ? { upconverter: USUAL_OFFSET } : one[0] || undefined, `Below 24 MHz: ${one[1]}`);
  })];
  if (typeof r.stick === 'object') {
    controls.push(labeled(frequencyField(r.stick.upconverter, inMhz, { bands: [OFFSETS], elsewhere: 'The frequency of an upconverter is from 24 to 1700 MHz.' }, (hz) => void choose({ upconverter: hz }, `The upconverter adds ${inMhz(hz)} MHz.`)), 'Frequency of the upconverter, in MHz'));
  }
  return [row('Below 24 MHz', WHY[now], ...controls),
    row('Bias tee', 'Puts about 4.5 volts on the antenna socket, for an amplifier or an active antenna there. It can damage other radios and devices on the same cable that don\'t expect it, and the stick itself if the antenna is a short circuit for direct current, as many are. It needs rtl_tcp. Leave it off unless you know that something there needs it.',
      flip(r.bias_tee ?? false, (v) => void editRadio(r.id, `Bias tee: ${v ? 'on, with voltage on the antenna socket' : 'off'}`, (o) => { if (v) o.bias_tee = true; else delete o.bias_tee; })))];
}
