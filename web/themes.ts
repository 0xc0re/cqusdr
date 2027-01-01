// Enlightenment e16 themes dress the windows. Without the art there is the plain look.
import { save, store } from './state.js';
import { coarse, drag, el, keysOf, small, text, toast, mhz } from './util.js';
import type { ThemeOffer } from './protocol-types.js';
import type { AnyWindow } from './windows.js';

/** A file, and how far from its top, right, bottom and left edge it must not be stretched, in pixels. */
type Picture = [file: string, top: number, right: number, bottom: number, left: number];
/** One piece of a frame. Its corners are a share of the window (P, of 1024) plus pixels (A), or of another piece if an
 *  origin isn't -1. Pictures and how they are repeated go by the state of the window: 'normal', 'normalActive' and more. */
type Part = {
  tlXP: number, tlXA: number, tlYP: number, tlYA: number, brXP: number, brXA: number, brYP: number, brYA: number, tlOrigin: number, brOrigin: number,
  minW: number, maxW: number, minH: number, maxH: number, isTitle: boolean, vertical: boolean,
  padLeft: number, padRight: number, padTop: number, padBottom: number, justification: number,
  button: string | null, action: string, img: Record<string, Picture>, tile?: Record<string, 'across' | 'down' | 'both'>,
};
type Borders = { left: number, right: number, top: number, bottom: number };
/** As much of theme.json as is used here. crates/etheme/src/theme.rs has all of it. */
type Described = {
  name: string, borders: Borders, parts: Part[], title: { color: string, effect: 'none' | 'shadow' | 'outline', shade?: string },
  widgets: { dialog: { normal: { bg: string } }, knob: { normal: { bg: string } } },
};
/** One made ready for the page. The title has a `strip` of its own where the frame has no good place for it. */
export type Theme = Described & { slug: string, version: string, strip: boolean, frameTop: number, minHeight: number, panel: string, mark: string, dark: boolean };
type Size = { w: number, h: number };
type Hooks = {
  place: (w: AnyWindow) => void, grow: (w: AnyWindow, from: Size, dx: number, dy: number) => void, redraw: (w: AnyWindow) => void,
  movable: (piece: HTMLElement, w: AnyWindow) => void,
};

let offered: ThemeOffer[] = []; // what the station has: slug, name and version
const themes = new Map<string, Promise<Theme | null>>(); // those that were looked at, by address
let current: Theme | null = null, wanted: { slug: string } | null = null, chosen: () => unknown = () => null, moved: Hooks = { place() {}, grow() {}, redraw() {}, movable() {} }, look: () => void = () => {};

/** The theme in use, or null. Its buttons are too small for fingers, which get the plain windows. */
export const skin = (): Theme | null => small.matches || coarse.matches ? null : current;
/** The theme for one window: a small receiver has no frame, which would take more room than it does, and a docked one has none, either. */
export const skinOf = (w: Pick<AnyWindow, 'el'>): Theme | null => w.el.classList.contains('shade') || w.el.classList.contains('docked') ? null : skin();
export const offers = (): ThemeOffer[] => offered;
/** The one the windows wear now, whatever was asked for. */
export const themeNow = (): string => current?.slug ?? 'plain';

/** `hooks`: `selected()` gives the focused window; `place`, `grow` and `redraw` act on one, and `movable` lets it be moved by a piece of its frame. */
export function connectThemes(hooks: Hooks & { selected: () => unknown }): void { chosen = hooks.selected; moved = hooks; }

/** `redraw` is called whenever all windows have to be dressed anew. */
export async function loadThemes(redraw: () => void): Promise<void> {
  await refreshThemes();
  look = redraw;
}
/** See what the station has now, and follow if the theme in use changed or is gone. */
export async function refreshThemes(list?: ThemeOffer[]): Promise<void> {
  try {
    if (!list) {
      const reply = await fetch('/api/themes');
      if (!reply.ok) return;
      list = await reply.json() as ThemeOffer[]; // the station's own, and looked at below
    }
  } catch { return; /* the plain look works without it */ }
  list = list.filter((t) => /^[\w-]{1,60}$/.test(t.slug) && /^\w+$/.test(t.version) && typeof t.name === 'string');
  if (!wanted || JSON.stringify(list) !== JSON.stringify(offered)) {
    offered = list;
    for (const at of themes.keys()) if (!list.some((t) => at === address(t))) themes.delete(at);
  }
  await setTheme(store.theme);
}

const address = (t: Pick<ThemeOffer, 'slug' | 'version'>): string => `${t.slug}?v=${t.version}`;
/** A theme's description, fetched once. Null if it can't be used. */
export function theme(slug: string): Promise<Theme | null> {
  const t = offered.find((q) => q.slug === slug);
  if (!t) return Promise.resolve(null);
  const at = address(t);
  let one = themes.get(at);
  if (!one) themes.set(at, one = fetchTheme(t).then((it) => { if (!it) themes.delete(at); return it; }));
  return one;
}
async function fetchTheme({ slug, version }: ThemeOffer): Promise<Theme | null> {
  try {
    const reply = await fetch(`/themes/${slug}/theme.json?v=${version}`);
    if (!reply.ok) return null;
    const it = await reply.json() as Described; // made by crates/etheme. isSound() throws or says no if it isn't one
    return isSound(it) ? prepare(slug, version, it) : null;
  } catch { return null; }
}

// Theme values end up in style rules, so only picture names, numbers and colors get through.
const isPicture = (p: unknown): boolean => Array.isArray(p) && typeof p[0] === 'string' && /^[\w-]+\.png$/.test(p[0]) && p.slice(1).every(Number.isFinite);
const SIDES = ['left', 'right', 'top', 'bottom'] as const;
const isColor = (c: string): boolean => /^#[0-9a-f]{6}$/i.test(c);
function isSound(t: Described): boolean {
  const w = t.widgets;
  return typeof t.name === 'string' && SIDES.every((k) => Number.isFinite(t.borders[k])) &&
    t.parts.every((p) => Object.values(p.img).every(isPicture)) &&
    isColor(w.dialog.normal.bg) && isColor(w.knob.normal.bg) && isColor(t.title.color) && (t.title.shade == null || isColor(t.title.shade));
}

const parts = (color: string): number[] => [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
/** From 0, black, to 1, white, as the eye sees it. */
const light = (color: string): number => { const [r = 0, g = 0, b = 0] = parts(color).map((v) => (v / 255) ** 2.2); return .2126 * r + .7152 * g + .0722 * b; };
/** The same color, moved toward black or white until `good`. */
function toward(end: number, color: string, good: (light: number) => boolean): string {
  for (let i = 0; i < 40 && !good(light(color)); i++) color = '#' + parts(color).map((v) => Math.round(v + (end - v) * .1).toString(16).padStart(2, '0')).join('');
  return color;
}

const STRIP = 24;
function prepare(slug: string, version: string, t: Described): Theme {
  const corners = t.parts.filter((p) => p.button && !p.brYP).map((p) => Math.max(p.brYA, p.tlYA + p.minH)), { left, right, top, bottom } = t.borders;
  // Where the frame has no good place for the title and its controls, they get a strip of their own inside it.
  const i = t.parts.findIndex((p) => p.isTitle), its = t.parts[i], spot = !its || its.vertical ? null : place(t.parts, i, Math.max(304, 230 + left + right), 240, 246);
  const strip = !its || !spot || spot.h < 16 || spot.w - its.padLeft - its.padRight < 190 || spot.y < 0 || spot.y > top;
  return {
    ...t, slug, version, strip, frameTop: top, borders: { left, right, top: top + (strip ? STRIP : 0), bottom }, minHeight: Math.max(0, ...corners) + bottom + 4,
    // The page writes in a light color on the panel and in a dark one on what is marked.
    panel: toward(0, t.widgets.dialog.normal.bg, (l) => l < .06), mark: toward(255, t.widgets.knob.normal.bg, (l) => l > .22),
    dark: !strip && light(t.title.color) < .18,
  };
}

/** Resolves once the windows wear it. Of several calls at once, the last counts. */
export async function setTheme(slug: string): Promise<void> {
  const mine = wanted = { slug }, next = await theme(slug);
  if (mine !== wanted) return;
  const same = next === current;
  current = next;
  if (same) return;
  const root = document.documentElement, set = (name: string, value: string | false | null | undefined) => value ? root.style.setProperty(name, value) : root.style.removeProperty(name);
  root.classList.toggle('themed', !!current);
  set('--panel', current?.panel);
  set('--mark', current?.mark);
  set('--ttl', current && titleColor(current));
  set('--ttls', current && titleShade(current));
  set('--chip', current?.dark && '#ffffffc8');
  look();
}
const titleColor = (t: Theme): string => t.strip ? 'var(--ink)' : t.title.color;
const titleShade = (t: Theme): string => t.strip || t.title.effect === 'none' ? 'none' : `1px 1px 0 ${t.title.shade ?? '#000'}`;

/** Where one frame piece goes. Follows Enlightenment's own BorderWinpartCalc, ported from themey's resolver.js (MIT). */
function place(parts: Part[], i: number, W: number, H: number, title: number, depth = 0): Size & { x: number, y: number } {
  const p = parts[i];
  if (depth > 8 || !p) return { x: 0, y: 0, w: 0, h: 0 };
  const box = { x: 0, y: 0, w: W, h: H };
  const a = p.tlOrigin >= 0 ? place(parts, p.tlOrigin, W, H, title, depth + 1) : box;
  const b = p.brOrigin >= 0 ? place(parts, p.brOrigin, W, H, title, depth + 1) : box;
  let x = ((p.tlXP * a.w) >> 10) + p.tlXA + a.x, y = ((p.tlYP * a.h) >> 10) + p.tlYA + a.y;
  const x2 = ((p.brXP * b.w) >> 10) + p.brXA + b.x, y2 = ((p.brYP * b.h) >> 10) + p.brYA + b.y;
  let w = x2 - x + 1, h = y2 - y + 1;
  if (p.isTitle && !p.vertical && p.maxW === 0) {
    const t = title + p.padLeft + p.padRight;
    if (w > t) { x += ((w - t) * p.justification) >> 10; w = t; }
    if (p.minW > 0 && w < p.minW) w = p.minW;
  } else if (p.maxW > 0 && w > p.maxW) { x = (x + x2 - p.maxW) >> 1; w = p.maxW; } else if (p.minW > 0 && w < p.minW) w = p.minW;
  if (p.isTitle && p.vertical && p.maxH === 0) {
    const t = title + p.padTop + p.padBottom;
    if (h > t) { y += ((h - t) * p.justification) >> 10; h = t; }
    if (p.minH > 0 && h < p.minH) h = p.minH;
  } else if (p.maxH > 0 && h > p.maxH) { y = (y + y2 - p.maxH) >> 1; h = p.maxH; } else if (p.minH > 0 && h < p.minH) h = p.minH;
  return { x, y, w, h };
}

const REPEAT: Record<string, [middle: string, size: string]> = { across: ['repeat stretch', 'auto 100%'], down: ['stretch repeat', '100% auto'], both: ['repeat', 'auto'] };
function paintPart(e: HTMLElement, t: Theme, [file, ...edges]: Picture, tile: string | undefined): void {
  const url = `url("/themes/${t.slug}/${file}?v=${t.version}")`, repeat = REPEAT[tile ?? ''], [middle, size] = repeat ?? ['stretch', '100% 100%'];
  if (edges.some(Boolean)) {
    e.style.background = 'none';
    e.style.borderImage = `${url} ${edges.join(' ')} fill / ${edges.map((v) => v + 'px').join(' ')} ${middle}`;
  } else {
    e.style.borderImage = 'none';
    e.style.background = `${url} 0 0/${size} border-box ${repeat ? 'repeat' : 'no-repeat'}`;
  }
}

// What a frame's own buttons do.
const JOBS: Record<string, [name: string, run: (w: AnyWindow) => void]> = {
  close: ['Close', (w) => w.close()],
  minimize: ['Minimize to its tag on the waterfall', (w) => {
    if (w.side) return w.close();
    w.icon = true;
    moved.place(w);
    moved.redraw(w);
    save();
  }],
  shade: ['Make it small', (w) => roll(w)],
  onAllDesktops: ['Lock the frequency', (w) => {
    if (w.side) return;
    w.lock = !w.lock;
    dress(w);
    toast(w.lock ? `Receiver ${w.id} is locked to ${mhz(w.f)}` : `Receiver ${w.id} is unlocked`);
    save();
  }],
  maximizeRestore: ['Enlarge or restore', (w) => enlarge(w)],
};
export function enlarge(w: AnyWindow): void {
  if (w.big) { [w.w, w.h] = w.big; w.big = null; } else { w.big = [w.w, w.h]; w.w = 560; w.h = 420; }
  moved.place(w);
  moved.redraw(w);
  save();
}
export function roll(w: AnyWindow): void {
  // The same press has just unrolled it, where World had no room for all.
  if (performance.now() - (w.unrolled ?? -Infinity) < 700) return;
  // It may have to move up to have room, and goes back unless it was moved since.
  if (!w.shade && w.raised && w.raised.to === w.y) w.y = w.raised.from;
  const { y } = w;
  w.shade = !w.shade;
  moved.place(w);
  w.raised = !w.shade && w.y !== y ? { from: y, to: w.y } : null;
  moved.redraw(w);
  save();
}

function build(w: AnyWindow): void {
  w.el.querySelectorAll('.part').forEach((x) => x.remove());
  w.skinned = skinOf(w)?.version ?? '';
  w.parts = [];
  w.el.classList.toggle('framed', !!w.skinned);
  // Every window has these two.
  for (const inner of [w.el.querySelector('header')!, w.el.querySelector<HTMLElement>('.in')!]) for (const k of [...SIDES, 'width', 'height'] as const) inner.style[k] = '';
  if (!w.skinned || !current) return;
  for (const p of current.parts) {
    const x: HTMLElement = el(p.button ? 'button' : 'div', 'part'), action = p.action.replace('ACTION_', '');
    x.style.zIndex = '2';
    w.parts.push(x);
    w.el.append(x);
    if (p.button) {
      const [label, run] = JOBS[p.button] ?? ['', () => {}];
      x.title = label;
      x.setAttribute('aria-label', p.button === 'close' && w.el.querySelector('header .cl')?.getAttribute('aria-label') || label);
      x.onclick = () => run(w);
      for (const [event, state] of [['pointerenter', 'hoverActive'], ['pointerleave', ''], ['pointerdown', 'pressedActive'], ['pointerup', 'hoverActive']] as const) x.addEventListener(event, () => { x.dataset.s = state; dress(w); });
    } else if (action.startsWith('RESIZE')) {
      const left = p.brXP < 512, sideways = action !== 'RESIZE_V', down = action !== 'RESIZE_H';
      x.dataset.a = sideways && down ? (left ? 'C' : 'B') : sideways ? 'H' : 'V';
      drag(x, () => ({ w: w.w, h: w.h, x: w.x }), (s, dx, dy) => {
        const from = s.x ?? 0;
        if (sideways && left) { w.x = Math.max(0, from + Math.min(dx, s.w - 230)); moved.grow(w, s, from - w.x, down ? dy : 0); } else moved.grow(w, s, sideways ? dx : 0, down ? dy : 0);
        moved.redraw(w);
      }, save);
    } else {
      x.dataset.a = 'MOVE';
      moved.movable(x, w);
    }
  }
}

/** Build the frame pieces once per theme, then keep them positioned. A docked window has none, and needs no size. */
export function frame(w: AnyWindow, W = 0, H = 0): void {
  if (w.skinned !== (skinOf(w)?.version ?? '')) build(w);
  if (!w.skinned || !current) return;
  const { borders, parts, strip, frameTop } = current, head = w.el.querySelector('header')!, body = w.el.querySelector<HTMLElement>('.in')!; // as in build()
  for (const k of keysOf(borders)) body.style[k] = borders[k] + 'px';
  if (strip) Object.assign(head.style, { left: borders.left + 'px', top: frameTop + 'px', width: W - borders.left - borders.right + 'px', height: STRIP + 'px' });
  head.classList.toggle('strip', strip);
  // One way to close is enough.
  head.classList.toggle('shuts', !parts.some((p) => p.button === 'close'));
  parts.forEach((p, i) => {
    const g = place(parts, i, W, H, w.side ? w.titleWidth : 246), x = w.parts?.[i];
    if (x) Object.assign(x.style, { left: g.x + 'px', top: g.y + 'px', width: g.w + 'px', height: g.h + 'px' });
    if (p.isTitle && !strip) Object.assign(head.style, { left: g.x + p.padLeft + 'px', top: g.y + Math.min(p.padTop, (g.h - 19) / 2 | 0) + 'px', width: g.w - p.padLeft - p.padRight + 'px', height: '19px' });
  });
  dress(w);
}

/** Pick each piece's artwork for the window's state: focused, hovered, pressed or locked. */
export function dress(w: AnyWindow): void {
  const now = current;
  if (!now || !skin() || !w.parts?.length || w.skinned !== now.version) return;
  const focus = w.side || w === chosen();
  now.parts.forEach((p, i) => {
    const x = w.parts?.[i];
    if (!x) return;
    let state = focus ? 'normalActive' : 'normal';
    if (p.button === 'onAllDesktops') { x.setAttribute('aria-pressed', !!w.lock); if (w.lock) state = 'pressedActive'; }
    if (x.dataset.s) state = x.dataset.s;
    if (!p.img[state]) state = 'normal';
    const img = p.img[state];
    if (img && x.dataset.i !== state) { x.dataset.i = state; paintPart(x, now, img, p.tile?.[state]); }
  });
}

/** A small window in a theme, to look at only. */
export function sample(t: Theme, W: number, H: number): HTMLDivElement {
  const box = el('div', 'sample'), pane = el('i'), name = text('span', t.name), { left, right, top, bottom } = t.borders;
  Object.assign(box.style, { width: W + 'px', height: H + 'px' });
  Object.assign(pane.style, { left: left + 'px', top: t.frameTop + 'px', right: right + 'px', bottom: bottom + 'px', background: t.panel });
  Object.assign(name.style, { color: titleColor(t), textShadow: titleShade(t), left: left + 6 + 'px', top: t.frameTop + 2 + 'px', width: W - left - right - 12 + 'px' });
  box.append(pane);
  t.parts.forEach((p, i) => {
    const g = place(t.parts, i, W, H, 120), x = el('i'), state = p.img.normalActive ? 'normalActive' : 'normal', img = p.img[state];
    Object.assign(x.style, { left: g.x + 'px', top: g.y + 'px', width: Math.max(0, g.w) + 'px', height: Math.max(0, g.h) + 'px' });
    if (img) paintPart(x, t, img, p.tile?.[state]);
    box.append(x);
    if (p.isTitle && !t.strip) Object.assign(name.style, { left: g.x + p.padLeft + 'px', top: g.y + Math.min(p.padTop, (g.h - 19) / 2 | 0) + 'px', width: Math.max(0, g.w - p.padLeft - p.padRight) + 'px' });
  });
  box.append(name);
  return box;
}
