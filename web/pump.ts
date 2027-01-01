// The frequency in large digits that roll one by one, as on a gas pump. They stand above the picture of a receiver.
import { station } from './state.js';
import { calm, coarse, el, mhz } from './util.js';

const NAMES = ['10 Hz', '100 Hz', '1 kHz', '10 kHz', '100 kHz', '1 MHz', '10 MHz', '100 MHz', '1 GHz']; // what one step of a place is
const TURN = 34 * Math.PI / 180, ROUND = 1.62; // from one digit of a drum to the next, and its radius in heights of a digit
const ROLL = 70;    // milliseconds in which a drum goes most of its way
const PULL = 18;    // pixels of a hand for one step
const NOTCH = 40;   // of a wheel; a trackpad sends many small ones
const LOWEST = 200, LOWEST_READING = 320; // pixels: a window lower than this has no room for them, and one with text needs more
/** How much higher they make a window. On a tablet windows are large already, and the picture gives way instead. */
export const pumpRoom = (): number => coarse.matches ? 0 : 54;

// The digits as lines, 20 wide and 32 high, so that they look the same on every computer. A nine is a six upside down.
const SIX = 'M15.6 6.2C14.4 4.5 12.6 3.5 10.4 3.5C5.8 3.5 3 8 3 16V20.5C3 25.4 5.8 28.5 10 28.5C14.2 28.5 17 25.4 17 20.8C17 16.2 14.2 13.4 10.2 13.4C6.4 13.4 3.6 16 3 19.6';
const LINES = [
  'M10 3.5C14.5 3.5 17 6.6 17 11V21C17 25.4 14.5 28.5 10 28.5C5.5 28.5 3 25.4 3 21V11C3 6.6 5.5 3.5 10 3.5Z',
  'M5 8.3L11.2 3.5V28.5',
  'M3.5 10.2C3.5 6.1 6.1 3.5 10 3.5C13.9 3.5 16.5 6 16.5 9.7C16.5 12.5 15.1 14.6 12.7 17.3L3.3 28.5H17',
  'M3.6 8.7C4.2 5.4 6.5 3.5 10 3.5C13.7 3.5 16.2 5.8 16.2 9.2C16.2 12.9 13.6 15.1 9.3 15.1C14.1 15.1 17 17.5 17 21.6C17 25.8 14.2 28.5 10 28.5C6.1 28.5 3.6 26.4 3 22.9',
  'M13.2 28.5V3.5L2.8 21.3H17.6',
  'M15.8 3.5H5.3L4.2 14.7C5.6 13.2 7.6 12.4 9.9 12.4C14.1 12.4 17 15.6 17 20.3C17 25.2 14.2 28.5 9.8 28.5C6.2 28.5 3.7 26.6 3 23.4',
  SIX, 'M3 3.5H17L8.2 28.5',
  'M10 15.2C6.4 15.2 4 12.9 4 9.4C4 5.8 6.4 3.5 10 3.5C13.6 3.5 16 5.8 16 9.4C16 12.9 13.6 15.2 10 15.2C5.8 15.2 3 17.8 3 21.8C3 25.8 5.8 28.5 10 28.5C14.2 28.5 17 25.8 17 21.8C17 17.8 14.2 15.2 10 15.2Z', SIX,
];
/** One digit of the frequency: the drum of a power of ten, where it is and where it goes, counted in digits. */
type Drum = { p: number, e: HTMLElement, at: number, to: number, faces: { svg: SVGSVGElement, path: Element, v: number | null }[], drawn: string | null };
const GLYPH = '<svg viewBox="0 0 20 32" aria-hidden="true"><path/></svg>';
const ones = (v: number): number => ((v % 10) + 10) % 10;

/** Fills `box`. `now` tells the frequency in kilohertz, `tune` sets another, and `typed` takes what was written. */
export function pump(box: HTMLElement, { now, tune, typed }: { now: () => Khz, tune: (f: Khz) => void, typed: (words: string) => void }): { show: () => void, fit: (height: number, reads: boolean) => void } {
  const glass = el('div', 'pump'), unit = el('button', 'unit');
  let drums: Drum[] = [], last = units(), at = 0, running = false;
  function units(): number { return Math.round(now() * 100); } // of 10 Hz
  const digit = (p: number): number => Math.floor(units() / 10 ** p) % 10;
  const step = (p: number, n: number): void => tune((units() + n * 10 ** p) / 100);
  glass.setAttribute('role', 'group');
  glass.ariaLabel = 'Frequency in MHz, digit by digit';
  unit.textContent = 'MHz';
  unit.title = 'Type a frequency';
  unit.onclick = type;
  box.append(glass);

  /** As many digits as the band needs, or the frequency itself. */
  const needed = (): number => String(Math.floor(Math.max(units() / 100, station.band?.hi ?? 0) / 1000)).length + 5;
  function build(): void {
    const many = Math.min(NAMES.length, needed());
    if (drums.length !== many) drums = Array.from({ length: many }, (_, p) => drum(p));
    const out: HTMLElement[] = [];
    for (const d of [...drums].reverse()) { out.push(d.e); if (d.p === 5 || d.p === 2) out.push(el('i')); }
    glass.replaceChildren(...out, unit);
    for (const d of drums) { d.to = d.at = digit(d.p); d.drawn = null; tell(d); }
    draw(0);
  }
  /** What a drum says without looking at it. */
  function tell(d: Drum): void {
    d.e.ariaValueNow = String(digit(d.p));
    d.e.ariaValueText = `${digit(d.p)}, ${mhz(now())} MHz`;
    d.e.classList.toggle('idle', d.p > 5 && units() < 10 ** d.p);
  }

  function drum(p: number): Drum {
    const e = el('div', p < 2 ? 'drum fine' : 'drum', `<s></s><s></s>${GLYPH.repeat(3)}`), d: Drum = { p, e, at: 0, to: 0, faces: [...e.querySelectorAll('svg')].map((svg) => ({ svg, path: svg.firstElementChild!, v: null })), drawn: null }; // see GLYPH
    let held: { y: number, n: number, moved: boolean } | null = null, turned = 0;
    e.setAttribute('role', 'spinbutton');
    e.tabIndex = p === 2 ? 0 : -1;
    e.ariaLabel = NAMES[p]!; // build() makes no more than have a name
    e.ariaValueMin = '0';
    e.ariaValueMax = '9';
    const upper = (k: MouseEvent): boolean => { const b = e.getBoundingClientRect(); return k.clientY < b.top + b.height / 2; };
    const point = (k: PointerEvent | null): void => { const on = k && k.pointerType !== 'touch' && !held?.moved; e.dataset.way = on ? upper(k) ? 'up' : 'down' : ''; };
    e.onpointerenter = () => { unit.textContent = NAMES[p]!; };
    e.onpointerleave = () => { point(null); if (glass.contains(unit)) unit.textContent = 'MHz'; };
    e.onpointerdown = (k) => { if (k.button) return; e.setPointerCapture(k.pointerId); held = { y: k.clientY, n: 0, moved: false }; };
    e.onpointermove = (k) => {
      point(k);
      if (!held) return;
      const n = Math.round((held.y - k.clientY) / PULL);
      if (n === held.n) return;
      step(p, n - held.n);
      Object.assign(held, { n, moved: true } satisfies Partial<typeof held>);
    };
    e.onpointerup = (k) => { if (held && !held.moved) step(p, upper(k) ? 1 : -1); held = null; };
    e.onpointercancel = () => { held = null; };
    // Everything after it becomes 0, which is how one gets to a round frequency.
    e.oncontextmenu = (k) => { k.preventDefault(); if (k.pointerType !== 'touch') tune(Math.floor(units() / 10 ** p) * 10 ** p / 100); };
    e.addEventListener('wheel', (k) => {
      k.preventDefault();
      k.stopPropagation();
      turned += k.deltaMode ? k.deltaY * NOTCH : k.deltaY;
      if (Math.abs(turned) < NOTCH) return;
      step(p, turned < 0 ? 1 : -1);
      turned = 0;
    }, { passive: false });
    const go = (q: number): void => { const next = drums[q]?.e; if (!next) return; for (const o of drums) o.e.tabIndex = -1; next.tabIndex = 0; next.focus(); };
    e.onkeydown = (k) => {
      if (k.ctrlKey || k.metaKey || k.altKey) return;
      const acts: Record<string, () => void> = { ArrowUp: () => step(p, 1), ArrowDown: () => step(p, -1), ArrowLeft: () => go(p + 1), ArrowRight: () => go(p - 1), Enter: type };
      const act = acts[k.key] ?? (/^\d$/.test(k.key) ? () => { step(p, +k.key - digit(p)); go(p - 1); } : null);
      if (!act) return;
      k.preventDefault();
      k.stopPropagation(); // or the window or the page would take it as well
      act();
    };
    return d;
  }

  function type(): void {
    const field = el('input');
    Object.assign(field, { value: mhz(now()), inputMode: 'decimal', autocomplete: 'off', maxLength: 40, ariaLabel: 'Frequency in kHz or MHz' });
    let over = false;
    const done = (keep: boolean, back: boolean): void => {
      if (over) return;
      over = true;
      const words = field.value.trim(), changed = words && words !== mhz(now());
      build();
      if (keep && changed) typed(words);
      if (back) unit.focus({ preventScroll: true });
    };
    field.onblur = () => done(true, false);
    field.onkeydown = (k) => {
      if (k.isComposing || k.key !== 'Enter' && k.key !== 'Escape') return;
      k.preventDefault();
      k.stopPropagation();
      done(k.key === 'Enter', true);
    };
    unit.textContent = 'MHz';
    glass.replaceChildren(field);
    field.focus();
    field.select();
  }

  /** Something else may be the frequency now. Each drum goes the way the frequency went. */
  function show(): void {
    if (glass.querySelector('input')) return;
    const to = units();
    if (!drums.length || drums.length !== Math.min(NAMES.length, needed())) { last = to; return build(); }
    if (to === last) return;
    const way = Math.sign(to - last);
    last = to;
    for (const d of drums) {
      let by = digit(d.p) - ones(d.to);
      if (by * way < 0) by += 10 * way;
      d.to += by;
      if (calm.matches) d.at = d.to;
      tell(d);
    }
    if (running) return;
    running = true;
    at = performance.now();
    requestAnimationFrame(roll);
  }
  function roll(t: ClockMs): void {
    running = draw(Math.min(60, Math.max(0, t - at))) && box.isConnected;
    at = t;
    if (running) requestAnimationFrame(roll);
  }
  /** False once every drum rests. */
  function draw(passed: number): boolean {
    const high = drums[0]?.faces[0]?.svg.clientHeight ?? 0;
    let moves = false;
    for (const d of drums) {
      if (!high) { d.at = d.to; continue; } // nobody sees them
      d.at = Math.abs(d.to - d.at) < .003 ? d.to : d.at + (d.to - d.at) * (1 - Math.exp(-passed / ROLL));
      moves ||= d.at !== d.to;
      const state = `${d.at} ${high}`;
      if (state === d.drawn) continue;
      d.drawn = state;
      const n = Math.round(d.at);
      d.faces.forEach((g, i) => {
        // What isn't in the middle lies round the drum: farther out, flatter and in the dark.
        const k = n + i - 1, v = ones(k), angle = (k - d.at) * TURN;
        if (g.v !== v) { g.v = v; g.path.setAttribute('d', LINES[v]!); /* ones() gives a digit */ g.path.setAttribute('transform', v === 9 ? 'rotate(180 10 16)' : ''); }
        g.svg.style.transform = `translateY(${(Math.sin(angle) * ROUND * high).toFixed(2)}px) scaleY(${Math.cos(angle).toFixed(3)})`;
        g.svg.style.opacity = Math.max(0, 1 - Math.abs(angle) / TURN * .86).toFixed(3);
      });
    }
    return moves;
  }
  /** In a window of this height. They go before anything else has to. */
  function fit(height: number, reads: boolean): void { box.hidden = height < (reads ? LOWEST_READING : LOWEST); if (!box.hidden) draw(0); }
  return { show, fit };
}
