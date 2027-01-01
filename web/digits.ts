// The wheel over a digit of a frequency tunes by that digit, and those below it stay as they are.
import { el, mhz } from './util.js';

const PLACES = 5, POINT = PLACES + 1; // decimals of a megahertz: the last digit is 10 Hz
const HALF = 5; // pixels, about half a digit
const PAUSE = 150, TURN = 60; // milliseconds after which a turn is a new one; a trackpad sends many small ones, a wheel about 100 at once
const full = (khz: Khz): string => (khz / 1000).toFixed(PLACES);
/** Where the digit of a place is in a frequency written in full. Place 0 is 10 Hz, 5 is 1 MHz. */
const indexOf = (words: string, place: number): number => words.length - 1 - place - (place >= PLACES ? 1 : 0);
const placeOf = (words: string, i: number): number => words.length - 1 - i - (i < words.length - POINT ? 1 : 0);

const FONT = ['fontFamily', 'fontSize', 'fontWeight', 'fontStyle', 'fontStretch', 'fontVariantNumeric', 'letterSpacing'] as const;
let ruler: HTMLSpanElement | undefined;
/** The left edge and width of each character, from the left edge of the field. A field can't be asked itself. */
function cells(field: HTMLInputElement, words: string): { x: number, w: number }[] {
  if (!ruler) { ruler = el('span', 'ruler', ''); ruler.ariaHidden = 'true'; document.body.append(ruler); }
  const css = getComputedStyle(field);
  for (const key of FONT) ruler.style[key] = css[key]; // `font` itself is empty where digits are set to one width
  ruler.textContent = words;
  const from = ruler.getBoundingClientRect().left, left = parseFloat(css.paddingLeft) + parseFloat(css.borderLeftWidth) - field.scrollLeft, range = document.createRange();
  return [...words].map((_, i) => { // whose text is what was just written
    range.setStart(ruler!.firstChild!, i);
    range.setEnd(ruler!.firstChild!, i + 1);
    const b = range.getBoundingClientRect();
    return { x: b.left - from + left, w: b.width };
  });
}

/** `now` tells the frequency in kilohertz, `tune` sets another, and `nudge` is for the wheel beside the digits. */
export function byDigit(field: HTMLInputElement, { now, tune, nudge }: { now: () => Khz, tune: (f: Khz) => void, nudge: (steps: number) => void }): { write: () => void, mark: () => void } {
  let over = false, place: number | null = null, x: number | null = null, long = 0, turned = 0, last = -Infinity, written = '';
  // What somebody is typing stays.
  const isOurs = () => document.activeElement !== field || field.value === written || field.value === mhz(now());
  const write = () => { if (isOurs()) field.value = written = over ? full(now()) : mhz(now()); };
  const mark = () => {
    const words = full(now()), i = place == null || !isOurs() ? -1 : indexOf(words, place), cell = i >= 0 ? cells(field, words)[i] : null;
    field.classList.toggle('digit', !!cell);
    if (cell) { field.style.setProperty('--dx', `${cell.x}px`); field.style.setProperty('--dw', `${cell.w}px`); }
  };
  const pick = (k: PointerEvent) => {
    if (k.pointerType === 'touch') return;
    // What moves under a hand that rests is the number, and the digit stays the same. With a digit more or less
    // all of them move, and then a hand that is not quite still counts as one that rests.
    // While it is over the field, `x` says where.
    if (over && Math.abs(k.clientX - x!) <= (full(now()).length === long ? 0 : HALF)) return;
    over = true;
    x = k.clientX;
    write();
    const words = full(now()), at = x - field.getBoundingClientRect().left;
    const near = cells(field, words).map((c, i) => ({ i, off: Math.abs(c.x + c.w / 2 - at), w: c.w })).filter((c) => words[c.i] !== '.').sort((a, b) => a.off - b.off)[0]!; // a frequency has digits
    place = near.off <= near.w ? placeOf(words, near.i) : null;
    long = words.length;
    mark();
  };
  field.addEventListener('pointerenter', pick);
  field.addEventListener('pointermove', pick);
  field.addEventListener('pointerleave', () => { over = false; place = null; x = null; write(); mark(); });
  field.addEventListener('input', mark);
  field.addEventListener('wheel', (k) => {
    k.preventDefault();
    if (!k.deltaY) return;
    const by = k.deltaMode ? k.deltaY * TURN : k.deltaY, isNew = k.timeStamp - last > PAUSE || by * turned < 0;
    last = k.timeStamp;
    turned = isNew ? by : turned + by;
    if (!isNew && Math.abs(turned) < TURN) return;
    turned = Math.sign(by) * 1e-9; // keeps the direction
    const d = by < 0 ? 1 : -1;
    if (place == null || !isOurs()) return nudge(d);
    tune(Math.round(now() * 100 + d * 10 ** place) / 100);
    write();
    mark();
  }, { passive: false });
  return { write, mark };
}
