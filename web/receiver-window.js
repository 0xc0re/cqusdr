// One receiver's window and its tag on the waterfall: building them and keeping them current.
import { aboveNoise, levelsNow } from './waterfall.js';
import { LOOKS, drawLook, lookOf, lookRoom } from './looks.js';
import { chooseLook } from './look-picker.js';
import { station } from './state.js';
import { GROUPS, MODES, kindOf, available, narrowest, oneSided, pass, usual } from './modes.js';
import { inStereo, secondsBehind, taped } from './audio.js';
import { at, goal, perPixel, view, width } from './view.js';
import { $, clamp, coarse, drag, el, mhz, small, tap, text } from './util.js';
import { levelBar, paintLevel } from './levels.js';
import { byDigit } from './digits.js';
import { pump, pumpRoom } from './pump.js';
import { canLink, isLinked } from './link-out.js';
import { ONLY_OURS, elsewhereWords, isBeside, isElsewhere, lateOf, showElsewhere } from './elsewhere.js';
import { READER, buildReader, tickReader } from './reader.js';
import { secondsAgo, seek } from './clock.js';
import { canShare, shareName } from './share.js';
import { canStereo, wantsStereo } from './stereo.js';

// Clarity is four plain choices that set the levels behind it. Changing a level yourself simply leaves none selected.
const STEPS = [['Raw', 0, 'Exactly as received'], ['Gentle', 30, 'A little less hiss'], ['Clear', 60, 'Easier to follow'], ['Strong', 90, 'For noisy signals']];
export const clarity = (c) => ({ clarity: c, whistle: c > 0, noise: c, tone: Math.round(c * .6), level: Math.round(c * .9) });
/** What a new receiver starts with: broadcast FM is clean enough to leave alone. */
export const firstClarity = (mode) => clarity(MODES[mode].mode === 'wfm' ? 0 : 30);

/** Fingers need larger buttons, and so larger windows. A phone has none, and keeps the sizes of a computer. */
const sized = (fine, touch) => coarse.matches && !small.matches ? touch : fine;
export const drawer = (r) => r.reads ? sized(106, 156) : sized(146, 208);
export const plainSize = (r) => ({ w: r.reads ? sized(360, 412) : sized(320, 412), h: (r.reads ? sized(330, 440) : sized(252, 330)) + (small.matches ? 0 : pumpRoom()) + lookRoom(r) + (r.more ? drawer(r) : 0) });

const draw = (d) => `<svg viewBox="0 0 20 20" aria-hidden="true">${d}</svg>`;
const HEADER = `<button class="nm"></button><input class="fr" inputmode="decimal" autocomplete="off" maxlength="40" aria-label="Frequency in kHz or MHz"><s></s>
<button class="mu" aria-label="Mute" title="Mute">${draw('<path d="M3 8v4h3l4 3V5L6 8z"/><path class="on" d="M13 7.5a4 4 0 0 1 0 5M15.3 5a7.5 7.5 0 0 1 0 10"/><path class="off" d="M13.5 8l4 4M17.5 8l-4 4"/>')}</button><button class="ex">${draw('<path class="further" d="M4 4.5h12v11H4zM4 8h12"/><path class="less" d="M4.5 14.5h11"/><path class="out" d="M12 3h5v5M8 17H3v-5M17 3l-6 6M3 17l6-6"/>')}</button><button class="cl" title="Remove">${draw('<path d="M6 6l8 8M14 6l-8 8"/>')}<span>Remove</span></button><div class="me"><i></i><b></b></div>`;
const tool = (cls, name, title, d) => `<button class="${cls}" title="${title}">${draw(d)}<span>${name}</span></button>`;
/** What "All controls" holds, one kind at a time. A window for text has so few that all of them show. */
const TABS = [['sound', 'Sound'], ['filter', 'Filter'], ['tools', 'Tools']];
export const tabOf = (name) => (TABS.find(([id]) => id === name) ?? TABS[0])[0];
const BODY = `<div class="pumps"></div><div class="pic"><canvas class="cu" role="img" aria-label="Close-up of the signal"></canvas><button class="lk" aria-haspopup="dialog" aria-expanded="false" title="Choose the picture and its colors">${draw('<path d="M2 14c2-8 4-8 6 0s4 0 5-5 3-3 5 1"/>')}<span></span></button><div class="st"></div></div>${READER}
<div class="face"><button class="so" title="Hear only this one">Solo</button></div>
<div class="tools"><select aria-label="Mode" title="Mode"></select>${tool('cb', 'Captions', 'Captions of this receiver', '<rect x="2.5" y="4.5" width="15" height="11" rx="2"/><path d="M9 8.5a2 2 0 1 0 0 3M14.5 8.5a2 2 0 1 0 0 3"/>')}${tool('ag', 'Replay', 'Hear the last 10 seconds again', '<path d="M4 10a6 6 0 1 0 2-4.5M6 2v4h4"/>')}${tool('zm', 'Zoom', 'Zoom in here', '<circle cx="8.5" cy="8.5" r="5"/><path d="M12.3 12.3L17 17M6.2 8.5h4.6"/><path class="plus" d="M8.5 6.2v4.6"/>')}${tool('ct', 'Clear', 'Clear decoded text', '<path d="M4 6h12M8 6V4h4v2M6 6l1 10h6l1-10"/>')}</div>
<div class="tabs"><div class="seg" role="tablist" aria-label="Controls">${TABS.map(([id, name]) => `<button role="tab" data-tab="${id}">${name}</button>`).join('')}</div><button class="mo"></button></div>
<div class="dw"><div role="tabpanel" data-pane="sound"><div class="row cl4"><span>Clarity</span><div class="seg" role="group" aria-label="Clarity"></div></div><div class="two rk"></div><div class="ew" hidden></div></div>
<div role="tabpanel" data-pane="filter"><div class="row ft"><span>Filter</span><div class="seg" role="group" aria-label="Filter"><button data-w=".7">Narrow</button><button data-w="1">Normal</button><button data-w="1.3">Wide</button></div></div>
<div class="act"><button class="dn" aria-label="Tune down">−</button><button class="up" aria-label="Tune up">+</button><button class="wh" title="Remove steady whistles">Whistles</button><button class="qu" title="Silence the hiss when nobody is talking">Quiet</button><button class="sb" title="Both channels, while the station has them">Stereo</button></div></div>
<div role="tabpanel" data-pane="tools"><div class="act"><button class="rc" title="Save the sound to a file">Record</button><button class="kp" title="Save this frequency">Bookmark</button><button class="lo" title="Add to logbook">Log</button><button class="gp" title="Box a piece of the waterfall to loop, identify and decode it">Grab</button><button class="sh" title="A link that opens on what you hear">Link</button><button class="co" title="Control from another program">Control</button></div></div><button class="ab"></button></div>`;

/** `acts` holds everything a control can do; see receivers.js. */
export function buildWindow(r, acts) {
  r.el = el('section', 'pan', `<header>${HEADER}</header><div class="in">${BODY}</div><div class="gr"></div>`);
  r.el.setAttribute('aria-label', 'Receiver ' + r.id);
  r.el.style.setProperty('--c', r.color);
  r.acts = acts;
  // On the whole screen its picture and text are taken out of the window.
  const q = r.q = (s) => r.el.querySelector(s) ?? $('whole').querySelector(s), input = (key) => q(`input[data-k=${key}]`);
  q('.nm').textContent = r.id;
  q('.cl').setAttribute('aria-label', 'Remove receiver ' + r.id);
  q('.cl4 .seg').append(...STEPS.map(([name, v, why]) => { const b = text('button', name); b.dataset.c = v; b.title = why; b.onclick = () => acts.clarity(v); return b; }));
  q('.face').prepend(levelBar('Volume', 'vol'));
  q('.rk').append(levelBar('Noise', 'noise'), levelBar('Tone', 'tone'), levelBar('Even out', 'level'), levelBar('Balance', 'pan', -100));

  const clicks = { '.cl': 'remove', '.nm': 'roll', '.mo': 'more', '.mu': 'mute', '.zm': 'near', '.so': 'solo', '.ag': 'again', '.cb': 'captions', '.qu': 'quiet', '.wh': 'whistle', '.sb': 'stereo', '.lo': 'log', '.rc': 'tape', '.kp': 'bookmark', '.ct': 'clear', '.co': 'link', '.sh': 'share', '.ex': 'expand', '.gp': 'grab', '.ab': 'about' };
  for (const selector in clicks) q(selector).onclick = acts[clicks[selector]];
  const tabs = [...q('.tabs .seg').children];
  for (const b of tabs) {
    const pane = q(`[data-pane=${b.dataset.tab}]`);
    pane.id = `pane-${r.id}-${b.dataset.tab}`;
    pane.setAttribute('aria-label', b.textContent);
    b.setAttribute('aria-controls', pane.id);
    b.onclick = () => acts.tab(b.dataset.tab);
  }
  q('.tabs .seg').onkeydown = (k) => {
    const d = { ArrowRight: 1, ArrowLeft: -1 }[k.key], n = tabs.indexOf(k.target);
    if (!d || n < 0) return;
    k.preventDefault();
    k.stopPropagation();
    const next = tabs.at((n + d) % tabs.length);
    next.click();
    next.focus();
  };
  r.close = acts.remove; // for the close button in a theme's frame
  q('.lk').onclick = () => chooseLook(r, q('.lk'), acts.look, drawOn);
  q('.cu').ondblclick = () => acts.whole();
  q('.dn').onclick = () => acts.nudge(-1);
  q('.up').onclick = () => acts.nudge(1);
  for (const b of r.el.querySelectorAll('.ft button')) b.onclick = () => acts.filter(MODES[r.mode].bw * b.dataset.w);
  for (const i of r.el.querySelectorAll('.lv input')) i.addEventListener('input', () => acts.level(i.dataset.k, +i.value));
  input('pan').ondblclick = acts.autoPlace;

  const freq = q('.fr');
  freq.onchange = () => acts.typed(freq.value);
  freq.onkeydown = (k) => {
    const d = { ArrowUp: 1, ArrowDown: -1 }[k.key];
    if (d) { k.preventDefault(); acts.nudge(d); }
    if (k.key === 'Enter') freq.blur();
  };
  r.digits = byDigit(freq, { now: () => r.f, tune: acts.byDigit, nudge: acts.nudge });
  r.pump = pump(q('.pumps'), { now: () => r.f, tune: acts.byDigit, typed: acts.typed });
  new ResizeObserver(() => r.pump.fit(r.el.classList.contains('shade') ? Infinity : r.el.clientHeight, r.reads)).observe(r.el);
  q('select').onchange = (k) => acts.mode(k.target.value);
  drag(q('.gr'), () => { acts.pick(); return { w: r.w, h: r.h }; }, acts.resize, acts.done);
  r.el.addEventListener('pointerdown', acts.pick);
  r.el.addEventListener('focusin', acts.pick);
  closeUpDrag(r, acts);
  buildTag(r, acts);
  buildReader(r);
}
/** On a phone the title bar keeps what is used most, as often nothing else shows, and removing goes to the rest.
 *  Elsewhere the choice of modes lies with the rest, as the title is what a window is moved by. */
function seat({ q }) {
  if (small.matches === !!q('.tools .cl')) return; // moving a button would take the keyboard off it
  if (small.matches) { q('.tools').append(q('.cl')); q('header s').before(q('select')); } else { q('header .me').before(q('.cl')); q('.tools').prepend(q('select')); }
}

/** The tag on the waterfall: slide it along the band, or pull the filter's edges. */
function buildTag(r, acts) {
  const p = r.probe = el('div', 'probe', '<div class="ln"></div><div class="pb"></div><div class="br"></div><div class="gb" title="Drag to tune"></div><div class="eg"></div><div class="eg"></div><button class="hd" tabindex="-1"></button>');
  p.style.setProperty('--c', r.color);
  let way = ''; // sideways tunes; on the waterfall, up and down goes through time as everywhere else on it
  const slide = (s, dx, dy) => {
    if (!way && Math.hypot(dx, dy) < 4) return;
    way ||= s.tall && Math.abs(dy) > Math.abs(dx) ? 'y' : 'x';
    if (way === 'y') return seek(s.ago - dy / 20);
    p.classList.add('moving');
    if (dx) acts.slide(s.f + dx * perPixel()); else acts.tune(s.f);
  };
  const letGo = () => { p.classList.remove('moving'); showTag(r); if (!way && r.icon && !small.matches) acts.restore(); acts.done(); };
  const hold = (e, tall) => drag(e, (k) => {
    // Shift or Grab draws a box, also from here.
    if (k.shiftKey || e.closest('.grab')) return null;
    way = '';
    acts.pick();
    return { f: r.f, tall, ago: secondsAgo() };
  }, slide, letGo);
  hold(p.querySelector('.hd'), false);
  // A pointer is dealt with above. From the keyboard a click has no count.
  p.querySelector('.hd').onclick = (k) => { if (k.detail) return; if (r.icon) acts.restore(); acts.pick(); r.q('.nm').focus({ preventScroll: true }); };
  hold(p.querySelector('.gb'), true);
  for (const e of [p.querySelector('.hd'), p.querySelector('.gb')]) e.addEventListener('pointercancel', () => { p.classList.remove('moving'); showTag(r); });
  // Pointing at a window shows where on the band it is.
  r.el.addEventListener('pointerenter', () => p.classList.add('lit'));
  r.el.addEventListener('pointerleave', () => p.classList.remove('lit'));
  p.querySelectorAll('.eg').forEach((edge, i) => drag(edge, () => { acts.pick(); p.classList.add('held'); return { bw: r.bw }; },
    (s, dx) => acts.filter(s.bw + (i ? dx : -dx) * perPixel() * (oneSided(r.mode) ? 1 : 2)), acts.done));
  for (const kind of ['pointerup', 'pointercancel']) p.addEventListener(kind, () => p.classList.remove('held'));
}

const seen = (r) => { const w = MODES[r.mode].see ?? r.bw * 1.8, [a, b] = pass(r); return [(a + b) / 2 - w / 2, w]; };

/** In the close-up, pull a filter edge to change its width, drag the middle to tune, click a trace to jump to it. */
function closeUpDrag(r, acts) {
  const c = r.q('.cu');
  const edge = (x) => {
    if (r.reads || !LOOKS[lookOf(r)].tunes) return 0;
    const [lo, w] = seen(r), [a, b] = pass(r), per = c.clientWidth / w, side = kindOf(r);
    return side !== 'lsb' && Math.abs(x - (b - lo) * per) < 9 ? 1 : side !== 'usb' && Math.abs(x - (a - lo) * per) < 9 ? -1 : 0;
  };
  let moved = 0;
  c.addEventListener('pointermove', (k) => { c.style.cursor = edge(k.offsetX) ? 'col-resize' : ''; });
  drag(c, (k) => { moved = 0; acts.pick(); return { f: r.f, bw: r.bw, side: edge(k.offsetX), per: seen(r)[1] / c.clientWidth }; }, (s, dx) => {
    moved = Math.max(moved, Math.abs(dx));
    if (s.side) acts.filter(s.bw + dx * s.side * s.per * (oneSided(r.mode) ? 1 : 2));
    else if (moved > 3) acts.tune(s.f - dx * s.per);
  }, (k) => {
    if (moved <= 3 && r.reads && r.mode !== 'FT8' && LOOKS[lookOf(r)].tunes) {
      const b = c.getBoundingClientRect(), [lo, w] = seen(r);
      acts.jump(lo + (k.clientX - b.left) / b.width * w, w * .06);
    }
    acts.done();
  });
}

const FRESH = 900; // milliseconds
const shown = new Set();
let lights = '';
/** The band steps back a little around what the receivers hear, so that it lies there as on a lit stage. */
export function drawStage() {
  for (const r of shown) if (!r.probe.isConnected) shown.delete(r);
  const lit = [...shown].map((r) => r.lit).filter(Boolean).sort((a, b) => a[0] - b[0]), stage = $('stage');
  stage.classList.toggle('on', !!lit.length);
  if (!lit.length) return; // it fades as it was
  const stops = [];
  let from = 0;
  for (const [a, b] of lit) { if (a > from) stops.push(`var(--dim) ${from}% ${a}%`); stops.push(`#0000 ${Math.max(a, from)}% ${Math.max(b, from)}%`); from = Math.max(from, b); }
  const words = `linear-gradient(90deg,${stops.join()},var(--dim) ${from}%)`;
  if (words !== lights) stage.style.background = lights = words;
}

/** The part of the band that shows a receiver's signal up close, with its neighbors. */
export function nearby(r) { const [a, b] = pass(r), w = Math.max(8, r.bw * 6); return { lo: (a + b - w) / 2, w }; }
/** Whether the view is that close to it, or on its way there. */
export function isNear(r) { const { lo, w } = goal(); return w <= nearby(r).w * 1.05 && r.f >= lo && r.f <= lo + w; }
function showNear(r) {
  const near = isNear(r), b = r.q('.zm');
  b.hidden = nearby(r).w >= station.band.hi - station.band.lo;
  if (r.closeBy === near) return;
  r.closeBy = near;
  b.classList.toggle('zoomed', near);
  b.title = near ? 'Zoom back out' : 'Zoom in here';
  b.setAttribute('aria-label', b.title);
}

/** The tag and the lines of a receiver. `alone` is false where the others are drawn, too, before `layTags`. */
export function showTag(r, alone = true) {
  showNear(r);
  const p = r.probe, x = at(r.f), [a, b] = pass(r), px = (f) => (f - r.f) / view.w * width(), L = px(a), R = px(b);
  p.style.display = x < 0 || x > 100 ? 'none' : '';
  p.style.left = x + '%';
  p.classList.toggle('icon', !!r.icon && !small.matches);
  // Its far edges are thin lines, where there is room for them beside the tuned one.
  const side = R - L < 6 ? 'none' : kindOf(r) === 'lsb' || b <= r.f ? 'left' : a >= r.f ? 'right' : 'both', middle = (L + R) / 2, broad = Math.max(5, R - L);
  p.dataset.edges = side;
  Object.assign(p.querySelector('.pb').style, { left: L + 'px', width: R - L + 'px' });
  Object.assign(p.querySelector('.br').style, { left: middle - broad / 2 + 'px', width: broad + 'px' });
  // It just went somewhere else, so for a moment show all of it.
  if (!(Math.abs(r.f - p.lately) < Math.max(r.bw, 1)) && !p.classList.contains('moving')) {
    p.classList.add('fresh');
    clearTimeout(p.settle);
    p.settle = setTimeout(() => p.classList.remove('fresh'), FRESH);
  }
  p.lately = r.f;
  r.lit = x < 0 || x > 100 ? null : [clamp(at(a), 0, 100), clamp(at(b), 0, 100)];
  drawStage();
  // All that is lit can be taken hold of. A very wide one only near its line, or nothing else in it could be clicked.
  const wide = R - L > 160, from = wide ? -12 : Math.min(L, -9), to = wide ? 12 : Math.max(R, 9);
  Object.assign(p.querySelector('.gb').style, { left: from + 'px', width: to - from + 'px' });
  p.querySelectorAll('.eg').forEach((e, i) => {
    e.style.left = (i ? R : L) + 'px';
    const fixed = kindOf(r) === (i ? 'lsb' : 'usb');
    e.style.display = R - L > 24 && !fixed ? '' : 'none';
  });
  const tag = p.querySelector('.hd');
  tag.replaceChildren(text('b', r.id), p.classList.contains('moving') ? mhz(r.f) : r.mode);
  tag.title = r.icon && !small.matches ? tap('Click to open this window again') : '';
  if (alone) layTags();
}
const ROW = 25, FIRST = 16, ROWS = 4, ASIDE = 5; // pixels, and as many rows as there can be
const wide = new Map(); // how wide a tag with these words is, as asking the browser each time would make it lay out the page
function widthOf(tag) {
  const key = `${coarse.matches} ${tag.dataset.with ?? ''} ${tag.textContent}`;
  if (!wide.has(key)) {
    const px = tag.offsetWidth;
    if (!px) return 0;
    if (wide.size > 500) wide.clear();
    wide.set(key, px);
  }
  return wide.get(key);
}
/** Every tag where it covers no other: beside its line in one of two rows, else on the line's other side, else
 *  further down. Who was there first keeps the usual place. */
export function layTags() {
  const put = [], W = width();
  for (const r of [...shown].filter((q) => q.probe.isConnected && q.probe.style.display !== 'none').sort((a, b) => a.i - b.i)) {
    const p = r.probe, tag = p.querySelector('.hd'), x = at(r.f) / 100 * W, long = widthOf(tag), usual = x > W * .88 || W - x < 90;
    const spots = [];
    for (let pair = 0; pair < ROWS; pair += 2) for (const flip of [usual, !usual]) for (const n of [r.i % 2, 1 - r.i % 2]) {
      const from = flip ? x - ASIDE - long : x + ASIDE;
      if (flip === usual || from >= 0 && from + long <= W) spots.push({ flip, from, to: from + long, row: pair + n });
    }
    const spot = spots.find((s) => !put.some((o) => o.row === s.row && s.from < o.to + 2 && s.to + 2 > o.from)) ?? spots[0];
    put.push(spot);
    p.classList.toggle('flip', spot.flip);
    tag.style.top = `${FIRST + spot.row * ROW}px`;
  }
}

const press = (e, on) => e.setAttribute('aria-pressed', !!on);
export function showWindow(r) {
  const { q } = r, writes = r.reads, normal = MODES[r.mode].bw, names = available();
  seat(r);
  const closed = r.el.classList.contains('shade'), alone = small.matches || r.el.classList.contains('docked'), more = alone ? `Receiver ${r.id} on the whole screen` : closed ? `Open up receiver ${r.id}` : `Make receiver ${r.id} small`;
  for (const s of ['.nm', '.ex']) { q(s).title = alone ? 'On the whole screen' : closed ? 'Open it up' : 'Make it small'; q(s).setAttribute('aria-label', more); }
  if (!alone) q('.ex').setAttribute('aria-expanded', !closed); else q('.ex').removeAttribute('aria-expanded');
  if (document.activeElement !== q('.fr')) { r.digits.write(); r.digits.mark(); }
  r.pump.show();
  if (!names.includes(r.mode)) names.push(r.mode);
  if (q('select').options.length !== names.length) {
    q('select').replaceChildren(...GROUPS.map(([label, all]) => {
      const group = el('optgroup');
      group.label = label;
      group.append(...all.filter((m) => names.includes(m)).map((m) => text('option', m)));
      return group;
    }).filter((g) => g.children.length));
  }
  q('select').value = r.mode;
  r.el.classList.toggle('voice', !writes);
  q('.rd').hidden = q('.ct').hidden = !writes;
  q('.dw').hidden = !r.more;
  q('.tabs .seg').hidden = !r.more || writes;
  for (const b of q('.tabs .seg').children) {
    const on = b.dataset.tab === r.tab;
    b.setAttribute('aria-selected', on);
    b.tabIndex = on ? 0 : -1;
    q(`[data-pane=${b.dataset.tab}]`).hidden = writes ? b.dataset.tab === tabOf() : !on;
  }
  q('header s').textContent = small.matches ? '' : r.mode; // seen while the choice of modes is not; see style.css
  for (const s of ['.rk', '.ft', '.wh', '.qu', '.ag', '.cl4', '.rc']) q(s).hidden = writes;
  // A program makes this speech, so there is nothing to clean up.
  for (const s of ['.ft', '.wh', '.qu', '.ag', '.cl4']) q(s).hidden ||= r.digital;
  for (const k of ['noise', 'tone', 'level']) q(`input[data-k=${k}]`).closest('.lv').hidden = r.digital;
  q('.cb').hidden = writes || !station.features.has('captions');
  r.el.toggleAttribute('data-nocc', !!r.nocc);
  q('.face').hidden = writes && r.mute && !r.more && !small.matches;
  q('.mo').setAttribute('aria-expanded', !!r.more);
  q('.mo').textContent = !r.more ? 'All controls' : writes ? 'Fewer controls' : 'Fewer';
  q('.mo').setAttribute('aria-label', r.more ? 'Fewer controls' : 'All controls');
  q('.ab').textContent = `About ${r.mode}`;
  q('.lk span').textContent = LOOKS[lookOf(r)].name;
  r.el.classList.toggle('tall', !!lookRoom(r));
  press(q('.mu'), r.mute);
  press(q('.so'), r.solo);
  press(q('.qu'), r.quiet);
  press(q('.wh'), r.fx.whistle);
  q('.sb').hidden = !canStereo(r);
  press(q('.sb'), wantsStereo(r));
  press(q('.cb'), !r.nocc);
  q('.sh').hidden = !canShare();
  q('.sh').setAttribute('aria-label', shareName());
  q('.co').hidden = !canLink();
  press(q('.co'), isLinked(r));
  for (const b of r.el.querySelectorAll('.ft button')) press(b, Math.abs(r.bw - Math.min(MODES[r.mode].max, normal * b.dataset.w)) < normal * .02);
  showLevels(r);
  showOthers(r);
  showTag(r);
  closeUp(r);
}
/** What changes with the other places it is heard from, which is told twice a second. */
export function showOthers(r) {
  const { q } = r, box = q('.ew'), on = isElsewhere(r), pan = q('input[data-k=pan]');
  showElsewhere(r, box);
  for (const s of ['.gp', '.rc']) {
    const b = q(s);
    b.usual ??= b.title;
    b.title = on ? ONLY_OURS : b.usual;
    if (on) b.setAttribute('aria-disabled', true); else b.removeAttribute('aria-disabled');
  }
  pan.disabled = isBeside(r);
  pan.closest('.lv').title = pan.disabled ? 'Beside has a side for each' : '';
  // The list is as long as it is, so the window gets as much longer. What can't be measured now stays as it was.
  const none = box.hidden || !r.more || r.tab !== 'sound' || small.matches, room = none ? 0 : box.offsetHeight ? box.offsetHeight + 8 : r.room ?? 0;
  if (room !== (r.room ?? 0)) r.acts.room(room);
}
export function showLevels(r) {
  for (const i of r.el.querySelectorAll('.lv input')) {
    const k = i.dataset.k;
    i.value = k === 'vol' ? r.vol : k === 'pan' ? (isBeside(r) ? 0 : r.pan * 100) : r.fx[k];
    paintLevel(i);
  }
  for (const b of r.el.querySelectorAll('.cl4 button')) press(b, +b.dataset.c === r.fx.clarity);
}

/** The picture of the signal, in the look this window was given. */
export function closeUp(r, now = performance.now()) {
  if (r.el.matches('.shade,.behind') && !r.whole || r.icon && !small.matches) return;
  drawOn(r, r.q('.cu'), now);
}
const drawOn = (r, canvas, now) => drawLook(r, canvas, ...seen(r), ...pass(r), now);

const FULL = 40, LINGER = 1000; // dB over the noise that fill the meter, and how long its peak stays
/** How strong the signal is: a thin line under the title that fills, a mark at its latest peak, and the number in the tip. */
function showMeter(r, over) {
  const now = performance.now(), db = Math.max(0, over || 0), part = Math.min(1, db / FULL), m = r.meter ??= { peak: 0, at: 0, said: '' };
  if (part >= m.peak || now - m.at > LINGER) { m.peak = part; m.at = now; }
  const [fill, peak] = r.q('.me').children, said = `${Math.round(db)} dB over the noise`;
  fill.style.transform = `scaleX(${part.toFixed(3)})`;
  peak.style.transform = `translateX(${(m.peak * 100).toFixed(1)}%)`;
  if (said !== m.said) r.q('header').title = m.said = said;
  r.probe.style.setProperty('--loud', Math.min(1, db / 25).toFixed(1));
}

const sample = new Float32Array(24);
/** What the window says about right now: someone talking, a replay, quiet gaps, or trouble. */
export function showStatus(r) {
  const [a, b] = pass(r);
  levelsNow(a, b - a, sample);
  // The server measures every receiver that runs. While paused, go by the picture.
  const heard = r.heard && performance.now() - r.heard.since < 1500 ? r.heard : null;
  const strongest = Math.max(...sample), unseen = !heard && strongest < 0;
  r.level = strongest < 0 ? 0 : (r.level ?? 0) * .7 + aboveNoise(strongest) * .3;
  showMeter(r, heard ? heard.snr : r.level);
  const talking = heard ? heard.active : r.level > 10, behind = secondsBehind(r.rid) - lateOf(r), replaying = r.replaying && behind > 1.5;
  if (r.replaying && !replaying && performance.now() - r.replaying > 3000) r.replaying = 0;
  r.q('.nm').toggleAttribute('data-on', talking && !r.reads && !r.stopped);
  r.el.classList.toggle('taping', taped(r.rid) != null);
  const tape = taped(r.rid);
  press(r.q('.rc'), tape != null);
  r.q('.rc').textContent = tape == null ? 'Record' : `Stop ${Math.floor(tape / 60)}:${String(Math.floor(tape % 60)).padStart(2, '0')}`;
  const from = elsewhereWords(r), still = from || (inStereo(r.rid) ? 'Stereo' : '');
  r.q('.st').toggleAttribute('data-from', !!from);
  r.q('.st').textContent = r.stopped || (tape != null ? 'Recording' : r.digital ? (r.talker && (talking || performance.now() - r.talkedAt < 6000) ? r.talker : talking ? 'Talking' : heard?.snr > 8 ? 'A signal, but no speech in it yet' : '') : r.reads ? r.unread && r.list.length ? 'Too near the edge to be read' : still : replaying ? `Replaying, ${Math.ceil(behind)} s behind` : !from && r.quiet && !talking && !unseen ? 'Quiet, nobody talking' : still);
  press(r.q('.ag'), r.replaying);
  r.q('.ag').title = r.replaying ? 'Back to live' : 'Hear the last 10 seconds again';
  if (r.reads) tickReader(r, r.stopped ? '' : r.unread || (r.mode === 'Weather fax' ? chartWords(r, unseen, talking || r.level > 10) : MODES[r.mode].waits ?? (talking || unseen ? 'Listening…' : MODES[r.mode].wide ? 'Nothing heard here yet.' : tap(`No ${r.mode} signal here. Click a trace above, or drag the tag.`))));
}
/** Charts are sent at a few known places and not all the time, so an empty window says which of that it is. */
function chartWords(r, unseen, something) {
  const all = usual('Weather fax'), others = all.filter((f) => Math.abs(f - r.f) > .3).map(mhz);
  const listed = others.length > 1 ? `${others.slice(0, -1).join(', ')} and ${others.at(-1)} MHz` : `${others[0]} MHz`;
  if (all.length && others.length === all.length) return `No chart here. On this band they are sent on ${listed}.`;
  if (unseen) return 'Listening…';
  // It may fade or pause, and the words should not come and go with it. Nor is a moment enough for them:
  // until the noise is known, just after the page opened, it seems to be a signal, too.
  const at = performance.now(), seen = r.sensed?.f === r.f && at - r.sensed.last < 15_000 ? r.sensed : (r.sensed = { f: r.f, since: at, last: at, sure: false });
  if (something) { seen.last = at; seen.sure ||= at - seen.since > 3000; } else if (!seen.sure) seen.since = seen.last = at;
  const now = seen.sure ? 'There is a signal here, but no chart has come from it yet.' : 'No chart is being sent here now.';
  return `${now} Drawing begins by itself when one is.${others.length ? ` Others on this band are on ${listed}.` : ''}`;
}
export const limitWidth = (r, bw) => clamp(bw, narrowest(r.mode), MODES[r.mode].max);
export const attach = (r) => { $('bench').append(r.el); $('scope').insertBefore(r.probe, $('aim')); shown.add(r); };
