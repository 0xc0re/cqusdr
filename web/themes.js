// Enlightenment e16 themes dress the windows. Without the art there is the plain look.
import { save, store } from './state.js';
import { $, coarse, drag, el, small, text, toast, mhz } from './util.js';

let offered = []; // what the station has: slug, name and version
const themes = new Map(); // those that were looked at, by address
let current = null, wanted = null, chosen = () => null, moved = {}, look = () => {};

/** The theme in use, or null. Its buttons are too small for fingers, which get the plain windows. */
export const skin = () => small.matches || coarse.matches ? null : current;
/** The theme for one window: a small receiver has no frame, which would take more room than it does. */
export const skinOf = (w) => w.el.classList.contains('shade') ? null : skin();
export const offers = () => offered;

/** `hooks`: `selected()` gives the focused window; `place`, `grow` and `redraw` act on one. */
export function connectThemes(hooks) { chosen = hooks.selected; moved = hooks; }

/** `redraw` is called whenever all windows have to be dressed anew. */
export async function loadThemes(redraw) {
  await refreshThemes();
  look = redraw;
}
/** See what the station has now, and follow if the theme in use changed or is gone. */
export async function refreshThemes(list) {
  try {
    if (!list) {
      const reply = await fetch('/api/themes');
      if (!reply.ok) return;
      list = await reply.json();
    }
  } catch { return; /* the plain look works without it */ }
  list = list.filter((t) => /^[\w-]{1,60}$/.test(t.slug) && /^\w+$/.test(t.version) && typeof t.name === 'string');
  if (!wanted || JSON.stringify(list) !== JSON.stringify(offered)) {
    offered = list;
    for (const at of themes.keys()) if (!list.some((t) => at === address(t))) themes.delete(at);
    $('theme').replaceChildren(...[...list.map((t) => [t.slug, t.name]), ['plain', 'Plain']].map(([value, name]) => Object.assign(text('option', name), { value })));
  }
  await setTheme(store.theme);
}

const address = (t) => `${t.slug}?v=${t.version}`;
/** A theme's description, fetched once. Null if it can't be used. */
export function theme(slug) {
  const t = offered.find((q) => q.slug === slug);
  if (!t) return Promise.resolve(null);
  const at = address(t);
  if (!themes.has(at)) themes.set(at, fetchTheme(t).then((it) => { if (!it) themes.delete(at); return it; }));
  return themes.get(at);
}
async function fetchTheme({ slug, version }) {
  try {
    const reply = await fetch(`/themes/${slug}/theme.json?v=${version}`);
    if (!reply.ok) return null;
    const it = await reply.json();
    return isSound(it) ? prepare(slug, version, it) : null;
  } catch { return null; }
}

// Theme values end up in style rules, so only picture names, numbers and colors get through.
const isPicture = (p) => Array.isArray(p) && /^[\w-]+\.png$/.test(p[0]) && p.slice(1).every(Number.isFinite);
const isColor = (c) => /^#[0-9a-f]{6}$/i.test(c);
function isSound(t) {
  const w = t.widgets;
  return typeof t.name === 'string' && ['left', 'right', 'top', 'bottom'].every((k) => Number.isFinite(t.borders[k])) &&
    t.parts.every((p) => Object.values(p.img).every(isPicture)) &&
    isColor(w.dialog.normal.bg) && isColor(w.knob.normal.bg) && isColor(t.title.color) && (t.title.shade == null || isColor(t.title.shade));
}

const parts = (color) => [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16));
/** From 0, black, to 1, white, as the eye sees it. */
const light = (color) => { const [r, g, b] = parts(color).map((v) => (v / 255) ** 2.2); return .2126 * r + .7152 * g + .0722 * b; };
/** The same color, moved toward black or white until `good`. */
function toward(end, color, good) {
  for (let i = 0; i < 40 && !good(light(color)); i++) color = '#' + parts(color).map((v) => Math.round(v + (end - v) * .1).toString(16).padStart(2, '0')).join('');
  return color;
}

const STRIP = 24;
function prepare(slug, version, t) {
  const corners = t.parts.filter((p) => p.button && !p.brYP).map((p) => Math.max(p.brYA, p.tlYA + p.minH)), { left, right, top, bottom } = t.borders;
  // Where the frame has no good place for the title and its controls, they get a strip of their own inside it.
  const i = t.parts.findIndex((p) => p.isTitle), spot = i < 0 || t.parts[i].vertical ? null : place(t.parts, i, Math.max(304, 230 + left + right), 240, 246);
  const strip = !spot || spot.h < 16 || spot.w - t.parts[i].padLeft - t.parts[i].padRight < 190 || spot.y < 0 || spot.y > top;
  return {
    ...t, slug, version, strip, frameTop: top, borders: { left, right, top: top + (strip ? STRIP : 0), bottom }, minHeight: Math.max(0, ...corners) + bottom + 4,
    // The page writes in a light color on the panel and in a dark one on what is marked.
    panel: toward(0, t.widgets.dialog.normal.bg, (l) => l < .06), mark: toward(255, t.widgets.knob.normal.bg, (l) => l > .22),
    dark: !strip && light(t.title.color) < .18,
  };
}

/** Resolves once the windows wear it. Of several calls at once, the last counts. */
export async function setTheme(slug) {
  const mine = wanted = { slug }, next = await theme(slug);
  if (mine !== wanted) return;
  const same = next === current;
  current = next;
  $('theme').value = current ? slug : 'plain';
  if (same) return;
  const root = document.documentElement, set = (name, value) => value ? root.style.setProperty(name, value) : root.style.removeProperty(name);
  root.classList.toggle('themed', !!current);
  set('--panel', current?.panel);
  set('--mark', current?.mark);
  set('--ttl', current && titleColor(current));
  set('--ttls', current && titleShade(current));
  set('--chip', current?.dark && '#ffffffc8');
  look();
}
const titleColor = (t) => t.strip ? 'var(--ink)' : t.title.color;
const titleShade = (t) => t.strip || t.title.effect === 'none' ? 'none' : `1px 1px 0 ${t.title.shade ?? '#000'}`;

/** Where one frame piece goes. Follows Enlightenment's own BorderWinpartCalc, ported from themey's resolver.js (MIT). */
function place(parts, i, W, H, title, depth = 0) {
  if (depth > 8) return { x: 0, y: 0, w: 0, h: 0 };
  const p = parts[i], box = { x: 0, y: 0, w: W, h: H };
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

const REPEAT = { across: ['repeat stretch', 'auto 100%'], down: ['stretch repeat', '100% auto'], both: ['repeat', 'auto'] };
function paintPart(e, t, [file, ...edges], tile) {
  const url = `url("/themes/${t.slug}/${file}?v=${t.version}")`, [middle, size] = REPEAT[tile] ?? ['stretch', '100% 100%'];
  if (edges.some(Boolean)) {
    e.style.background = 'none';
    e.style.borderImage = `${url} ${edges.join(' ')} fill / ${edges.map((v) => v + 'px').join(' ')} ${middle}`;
  } else {
    e.style.borderImage = 'none';
    e.style.background = `${url} 0 0/${size} border-box ${REPEAT[tile] ? 'repeat' : 'no-repeat'}`;
  }
}

// What a frame's own buttons do.
const JOBS = {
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
export function enlarge(w) {
  if (w.big) { [w.w, w.h] = w.big; w.big = null; } else { w.big = [w.w, w.h]; w.w = 560; w.h = 420; }
  moved.place(w);
  moved.redraw(w);
  save();
}
export function roll(w) {
  // The same press has just unrolled it, where World had no room for all.
  if (performance.now() - w.unrolled < 700) return;
  // It may have to move up to have room, and goes back unless it was moved since.
  if (!w.shade && w.raised?.to === w.y) w.y = w.raised.from;
  const { y } = w;
  w.shade = !w.shade;
  moved.place(w);
  w.raised = !w.shade && w.y !== y ? { from: y, to: w.y } : null;
  moved.redraw(w);
  save();
}

function build(w) {
  w.el.querySelectorAll('.part').forEach((x) => x.remove());
  w.skinned = skinOf(w)?.version ?? '';
  w.parts = [];
  w.el.classList.toggle('framed', !!w.skinned);
  for (const inner of [w.el.querySelector('header'), w.el.querySelector('.in')]) for (const k of ['left', 'top', 'right', 'bottom', 'width', 'height']) inner.style[k] = '';
  if (!w.skinned) return;
  for (const p of current.parts) {
    const x = el(p.button ? 'button' : 'div', 'part'), action = p.action.replace('ACTION_', '');
    x.style.zIndex = 2;
    w.parts.push(x);
    w.el.append(x);
    if (p.button) {
      const [label, run] = JOBS[p.button] ?? ['', () => {}];
      x.title = label;
      x.setAttribute('aria-label', p.button === 'close' && w.el.querySelector('header .cl')?.getAttribute('aria-label') || label);
      x.onclick = () => run(w);
      for (const [event, state] of [['pointerenter', 'hoverActive'], ['pointerleave', ''], ['pointerdown', 'pressedActive'], ['pointerup', 'hoverActive']]) x.addEventListener(event, () => { x.dataset.s = state; dress(w); });
    } else if (action.startsWith('RESIZE')) {
      const left = p.brXP < 512, sideways = action !== 'RESIZE_V', down = action !== 'RESIZE_H';
      x.dataset.a = sideways && down ? (left ? 'C' : 'B') : sideways ? 'H' : 'V';
      drag(x, () => ({ w: w.w, h: w.h, x: w.x }), (s, dx, dy) => {
        if (sideways && left) { w.x = Math.max(0, s.x + Math.min(dx, s.w - 230)); moved.grow(w, s, s.x - w.x, down ? dy : 0); } else moved.grow(w, s, sideways ? dx : 0, down ? dy : 0);
        moved.redraw(w);
      }, save);
    } else {
      x.dataset.a = 'MOVE';
      drag(x, () => ({ x: w.x, y: w.y }), (s, dx, dy) => { w.x = s.x + dx; w.y = s.y + dy; moved.place(w, true); }, save);
      x.ondblclick = () => roll(w);
    }
  }
}

/** Build the frame pieces once per theme, then keep them positioned. */
export function frame(w, W, H) {
  if (w.skinned !== (skinOf(w)?.version ?? '')) build(w);
  if (!w.skinned) return;
  const { borders, parts } = current, head = w.el.querySelector('header'), body = w.el.querySelector('.in');
  for (const k in borders) body.style[k] = borders[k] + 'px';
  if (current.strip) Object.assign(head.style, { left: borders.left + 'px', top: current.frameTop + 'px', width: W - borders.left - borders.right + 'px', height: STRIP + 'px' });
  head.classList.toggle('strip', current.strip);
  // One way to close is enough.
  head.classList.toggle('shuts', !parts.some((p) => p.button === 'close'));
  parts.forEach((p, i) => {
    const g = place(parts, i, W, H, w.side ? w.titleWidth : 246);
    Object.assign(w.parts[i].style, { left: g.x + 'px', top: g.y + 'px', width: g.w + 'px', height: g.h + 'px' });
    if (p.isTitle && !current.strip) Object.assign(head.style, { left: g.x + p.padLeft + 'px', top: g.y + Math.min(p.padTop, (g.h - 19) / 2 | 0) + 'px', width: g.w - p.padLeft - p.padRight + 'px', height: '19px' });
  });
  dress(w);
}

/** Pick each piece's artwork for the window's state: focused, hovered, pressed or locked. */
export function dress(w) {
  if (!skin() || !w.parts?.length || w.skinned !== current.version) return;
  const focus = w.side || w === chosen();
  current.parts.forEach((p, i) => {
    const x = w.parts[i];
    let state = focus ? 'normalActive' : 'normal';
    if (p.button === 'onAllDesktops') { x.setAttribute('aria-pressed', !!w.lock); if (w.lock) state = 'pressedActive'; }
    if (x.dataset.s) state = x.dataset.s;
    if (!p.img[state]) state = 'normal';
    if (p.img[state] && x.dataset.i !== state) { x.dataset.i = state; paintPart(x, current, p.img[state], p.tile?.[state]); }
  });
}

/** A small window in a theme, to look at only. */
export function sample(t, W, H) {
  const box = el('div', 'sample'), pane = el('i'), name = text('span', t.name), { left, right, top, bottom } = t.borders;
  Object.assign(box.style, { width: W + 'px', height: H + 'px' });
  Object.assign(pane.style, { left: left + 'px', top: t.frameTop + 'px', right: right + 'px', bottom: bottom + 'px', background: t.panel });
  Object.assign(name.style, { color: titleColor(t), textShadow: titleShade(t), left: left + 6 + 'px', top: t.frameTop + 2 + 'px', width: W - left - right - 12 + 'px' });
  box.append(pane);
  t.parts.forEach((p, i) => {
    const g = place(t.parts, i, W, H, 120), x = el('i'), state = p.img.normalActive ? 'normalActive' : 'normal';
    Object.assign(x.style, { left: g.x + 'px', top: g.y + 'px', width: Math.max(0, g.w) + 'px', height: Math.max(0, g.h) + 'px' });
    if (p.img[state]) paintPart(x, t, p.img[state], p.tile?.[state]);
    box.append(x);
    if (p.isTitle && !t.strip) Object.assign(name.style, { left: g.x + p.padLeft + 'px', top: g.y + Math.min(p.padTop, (g.h - 19) / 2 | 0) + 'px', width: Math.max(0, g.w - p.padLeft - p.padRight) + 'px' });
  });
  box.append(name);
  return box;
}
