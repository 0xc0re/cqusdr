// How it looks on this device: the colors of the waterfall, what is drawn on it, and the frames of the windows.
import { drawMarks } from './labels.js';
import { levelBar, paintLevel } from './levels.js';
import { rampButtons } from './look-picker.js';
import { drawOthers } from './others.js';
import { receivers } from './receivers.js';
import { openPage, own, part, redraw as redrawPage, setOwn, way } from './settings-kit.js';
import { isOwner, save, store } from './state.js';
import { canRelief, setRelief } from './relief.js';
import { offers, sample, setTheme, theme, themeNow } from './themes.js';
import { useRamp } from './tones.js';
import { redraw } from './view.js';
import { drawWords } from './words.js';
import { coarse, el, small, text } from './util.js';
import type { ThemeOffer } from './protocol-types.js';

const WIDE = 288, HIGH = 150; // a sample as it is drawn; style.css makes it smaller
const repaint = () => { useRamp(); for (const r of receivers) r.drawing = null; redraw(); };

/** A bar of one's own taste. The middle is what the waterfall does by itself. */
function taste(name: string, key: 'bright' | 'contrast'): HTMLElement {
  const bar = levelBar(name, key, -100), i = bar.querySelector('input')!; // levelBar() put it there
  i.defaultValue = String(store[key]);
  paintLevel(i);
  // The page may have put these into the bar that was there before; see settings.ts.
  const set = (me: EventTarget | null, to?: number) => { if (!(me instanceof HTMLInputElement)) return; const v = to ?? +me.value; me.value = String(v); store[key] = v; paintLevel(me); repaint(); save(); };
  i.oninput = (e) => set(e.currentTarget);
  i.ondblclick = (e) => set(e.currentTarget, 0);
  bar.title = 'Double-click for automatic';
  return bar;
}
const samples = new Map<string, HTMLElement>(); // theme and version -> its picture, which is made once
function picture({ slug, version }: ThemeOffer): HTMLElement {
  const key = `${slug} ${version}`;
  if (!samples.has(key)) {
    const e = el('i', 'frame');
    e.setAttribute('aria-hidden', true);
    samples.set(key, e);
    theme(slug).then((t) => { if (t) e.append(sample(t, WIDE, HIGH)); });
  }
  return samples.get(key)!; // it was put there just now, or before
}
let cards: HTMLElement | null = null; // stays while the themes are the same, so that the pictures are not made anew
function themeCards(): HTMLElement {
  const all = [{ slug: 'plain', name: 'Plain', version: '' }, ...offers()], now = themeNow(), key = JSON.stringify(all);
  if (cards?.dataset.key !== key) {
    cards = el('div', 'looks');
    Object.assign(cards.dataset, { key, name: 'Windows' });
    cards.setAttribute('role', 'group');
    cards.setAttribute('aria-label', 'Windows');
    cards.append(...all.map((t) => {
      const b = el('button');
      b.append(t.slug === 'plain' ? el('i', 'frame plain') : picture(t), text('span', t.name));
      b.dataset.theme = t.slug;
      b.onclick = () => { if (store.theme !== t.slug) setOwn('theme', t.slug, `Windows: ${t.name}`, wear); };
      return b;
    }));
  }
  for (const b of cards.querySelectorAll('button')) b.setAttribute('aria-pressed', b.dataset.theme === now);
  return cards;
}
const wear = (slug: string) => setTheme(slug).then(redrawPage);
export function lookPage(): HTMLElement[] {
  const ramps = el('div', 'looks');
  ramps.id = 'ramps';
  ramps.dataset.name = 'Colors';
  ramps.setAttribute('role', 'group');
  ramps.setAttribute('aria-label', 'Waterfall colors');
  ramps.append(...rampButtons(false, (id, name) => setOwn('ramp', id, `Colors: ${name}`, repaint)));
  const tone = el('div', 'tone');
  tone.dataset.name = 'Brightness and contrast';
  tone.append(taste('Brightness', 'bright'), taste('Contrast', 'contrast'));
  return [...part('Waterfall'), ramps, tone,
    own('ground', 'Quiet background', 'Static stays dark, and noisy parts of a band are brought down', repaint),
    own('calm', 'Fade steady lines', 'Thin lines that never change, mostly from electronics', redraw),
    own('words', 'Words on the waterfall', 'What was said or decoded, where it was sent', () => { drawWords(); drawMarks(); }),
    own('tint', 'Signal line in color', '', redraw),
    ...canRelief() ? [own('relief', 'Waterfall in 3D', 'Height is strength, and the past lies behind', setRelief)] : [],
    own('others', 'Where others listen', '', drawOthers),
    ...part('Windows', small.matches || coarse.matches ? 'Frames need a mouse, so here they only change the colors.' : ''), themeCards(),
    ...(isOwner() ? [way('Themes for everyone', 'Made for Enlightenment, as .etheme files', '', () => openPage('themes'))] : [])];
}
