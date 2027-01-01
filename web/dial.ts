// The frequency scale with the named parts of the band.
import { station } from './state.js';
import { at, view, width } from './view.js';
import { $, el, text } from './util.js';

const PART_COLORS = ['#6f8f86', '#b08f4a', '#5c87a3'];

export function drawDial(): void {
  const b = station.band;
  if (!b) return;
  const rough = view.w / (width() / 110), power = 10 ** Math.floor(Math.log10(rough));
  const major = [1, 2, 5, 10].map((k) => k * power).find((k) => k >= rough)!, minor = major / 5, parts: HTMLElement[] = []; // ten times the power is always more
  for (let i = Math.ceil(view.lo / minor); i * minor <= view.lo + view.w; i++) {
    const x = at(i * minor), big = i % 5 === 0, tick = el('i');
    tick.style.left = x + '%';
    tick.style.height = (big ? 7 : 4) + 'px';
    parts.push(tick);
    if (big && x > 3 && x < 97) {
      const label = text('span', String(+(i * minor / 1000).toFixed(6)));
      label.style.left = x + '%';
      parts.push(label);
    }
  }
  b.segments.forEach(([f, name], i) => {
    const from = Math.max(0, at(f)), to = Math.min(100, at(b.segments[i + 1]?.[0] ?? b.hi));
    if (to <= from) return;
    const part = el('b');
    Object.assign(part.style, { left: from + '%', width: to - from + '%', background: PART_COLORS[i % 3] });
    if ((to - from) / 100 * width() > name.length * 7 + 14) part.append(text('em', name));
    parts.push(part);
  });
  $('dial').replaceChildren(...parts);
  $('za').hidden = view.w > (b.hi - b.lo) * .985;
}
/** The named part of the band a frequency is in. */
export const partAt = (f: Khz): string | undefined => station.band?.segments.filter((s) => s[0] <= f).at(-1)?.[1];
