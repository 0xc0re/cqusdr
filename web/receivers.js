// The listener's own receivers: opening, tuning, arranging and removing them.
import { MODES, available, isVoice, kindOf, modeFor, oneSided, pass, reads, usual } from './modes.js';
import { again, endReplay, mixAll, retune, startListening, stopListening } from './link.js';
import { connectLinks, isLinked, tellLink, toggleLink, unlink } from './link-out.js';
import { isOn, startTape, stopTape, taped } from './audio.js';
import { keepThis } from './bookmarks.js';
import { isLive, live, playhead } from './clock.js';
import { endLine, heard } from './heard.js';
import { addLogEntry } from './logbook.js';
import { onLine } from './pictures.js';
import { openGoTo, readings } from './go-to.js';
import { best, chart, isAtEdge, isClear, settle, signals, snap, under } from './signals.js';
import { share } from './share.js';
import { station, store, save, beforeSave } from './state.js';
import { canStereo, onMobileData, onOtherLine, wantsStereo } from './stereo.js';
import { TOP, at, center, glide, goal, inView, view, wholeBand, width } from './view.js';
import { lookRoom } from './looks.js';
import { tickLooks } from './look-picker.js';
import { setGrab } from './grab.js';
import { goWhole, leaveWhole, tickWhole, wholeOne } from './whole.js';
import { connectThemes, dress, roll } from './themes.js';
import { bring, setupSheet } from './sheet.js';
import { grow, homeOf, inWorld, place, placeAll, raise, setReceivers, spot, tall, tidy, wide } from './windows.js';
import { addRow, attach, buildWindow, clarity, firstClarity, closeUp, drawer, isNear, limitWidth, nearby, plainSize, showLevels, showStatus, showTag, showWindow } from './receiver-window.js';
import { $, calm, clamp, coarse, el, mhz, day, say, small, toast, hideToast, utc } from './util.js';

const COLORS = ['#ffa24a', '#86cbff', '#ffe071', '#ff9fc6', '#ff8371', '#cdb8ff'];
const COUNT = ['No', 'One', 'Two', 'Three', 'Four', 'Five', 'Six'];
const KEPT = ['f', 'mode', 'bw', 'vol', 'pan', 'mute', 'more', 'shade', 'icon', 'lock', 'big', 'fx', 'quiet', 'stereo', 'panned', 'nocc', 'linked', 'look', 'door', 'x', 'y', 'w', 'h'];

export let receivers = [];
export let selected = null;
export const isOpenAt = (f, near = .08) => receivers.some((r) => Math.abs(r.f - f) < near);
const keep = (r) => ({ ...Object.fromEntries(KEPT.map((k) => [k, r[k]])), ...homeOf(r) });

setupSheet((r) => pick(r), (r) => goWhole(r));
connectThemes({ selected: () => selected, place, grow, redraw: (w) => { if (!w.side) { showTag(w); closeUp(w); } } });
beforeSave(() => { if (station.band && ready) store.layouts[station.band.id] = receivers.map(keep); });
let putBack = false;
/** Open what nobody asked for just now, which must not push away what lies in a phone's tray. */
function byItself(act) { putBack = true; try { return act(); } finally { putBack = false; } }
let ready = false; // nothing is saved for a band until its old layout is back

const isFull = () => receivers.length >= Math.min(station.maxReceivers, 26);
/** Open a receiver. `o` needs a mode and a frequency; anything else overrides the defaults. */
export function add(o) {
  const most = Math.min(station.maxReceivers, 26);
  if (isFull()) {
    toast(`${COUNT[most] ?? most} ${most === 1 ? 'receiver is' : 'receivers are'} running. Remove one to add another.`);
    return null;
  }
  if (!MODES[o.mode] || !Number.isFinite(o.f)) return null;
  let i = 0;
  while (receivers.some((r) => r.i === i)) i++;
  const writes = reads(o.mode);
  const r = {
    bw: MODES[o.mode].bw, vol: 70, pan: 0, mute: writes && !MODES[o.mode].heard, solo: false, more: false, shade: true, look: writes ? 'waterfall' : store.look, quiet: o.mode === 'FM', digital: !!MODES[o.mode].digital, list: [], ...o,
    fx: { ...firstClarity(o.mode), ...o.fx }, reads: writes, i, id: String.fromCharCode(65 + i), color: COLORS[i % COLORS.length],
  };
  r.bw = limitWidth(r, r.bw);
  if (!(r.w > 0 && r.h > 0)) Object.assign(r, plainSize(r));
  // A layout from before there were captions and tools has no room for them.
  r.h = Math.max(r.h, plainSize(r).h);
  r.extra = r.more ? drawer(r) : 0;
  // Nor has one from before there was a magnifier; narrower ones were made so by hand.
  if ((coarse.matches || r.w >= 290) && !small.matches) r.w = Math.max(r.w, plainSize(r).w);
  if (r.x == null && !small.matches && !inWorld()) Object.assign(r, spot(wide(r), tall(r), null, r.f));
  buildWindow(r, actions(r));
  attach(r);
  receivers.push(r);
  r.onDecoded = ({ payload: p, at_ms }, entry) => {
    if (p.type === 'message' && !r.reads) { r.talker = p.text; r.talkedAt = performance.now(); showStatus(r); } else if (entry) addRow(r, entry);
    else if (p.type === 'picture') onLine(r, p, at_ms);
  };
  r.onStopped = r.onOpened = () => showStatus(r);
  r.onTrouble = (message) => {
    // The sound goes on, and the window says why there are no words.
    if (!r.reads || !isAtEdge(r.f) || !message.startsWith('This mode needs more room')) return false;
    r.unread = 'You can hear this one, but it is too near the edge of the band to be read.';
    showStatus(r);
    return true;
  };
  startListening(r);
  setReceivers(receivers);
  spread();
  place(r);
  if (!putBack) root(r);
  showWindow(r);
  // Only now does it have its size, to show the end of what is in it.
  if (o.list) addRow(r); else begin(r);
  pick(r, putBack);
  mixAll();
  return r;
}

/** A window grows out of the point on its line that was clicked, and goes back there. Without a click that is where it is tied to the line. */
function root(r) {
  if (small.matches || r.x == null) return;
  const x = clamp(at(r.f), 0, 100) / 100 * width(), y = r.clicked == null ? r.y + 15 : r.clicked - TOP;
  r.el.style.transformOrigin = `${x - r.x}px ${y - r.y}px`;
  r.el.classList.add('rooted');
}
const LEAVING = 160; // milliseconds, as in style.css
function takeAway(r) {
  if (small.matches || calm.matches || r.icon) return r.el.remove();
  root(r);
  r.el.inert = true;
  r.el.classList.remove('sel');
  r.el.classList.add('leaving');
  setTimeout(() => r.el.remove(), LEAVING);
}

const MOST_BEFORE = 30;
/** What a window that writes begins with: the last lines already decoded where it listens now. */
function begin(r) {
  r.openedAt = playhead();
  r.list = [];
  r.old = null;
  recall(r);
}
function recall(r) {
  if (!r.reads || r.pic || r.list.length || !(r.openedAt > 0)) return;
  const decoder = MODES[r.mode].decoder, many = { morse: 'cwskim', rtty: 'rttyskim' }[decoder];
  const lines = [decoder, many].filter(Boolean).flatMap((d) => heard(d)).filter((e) => e.ms < r.openedAt && covers(r, e.f)).sort((a, b) => a.ms - b.ms).slice(-MOST_BEFORE);
  if (!lines.length) return;
  lines.forEach(endLine);
  r.list = lines;
  r.old = new Set(lines);
  addRow(r);
}
/** Whether something at `f` is in what a receiver hears. */
function covers(r, f) {
  const [lo, hi] = pass(r), wide = (MODES[r.mode].wide ?? 0) / 2;
  return f >= Math.min(lo, r.f - wide) - .05 && f <= Math.max(hi, r.f + wide) + .05;
}

/** Select a receiver. On a phone it also comes up in the tray, unless it's done `quietly`. */
export function pick(r, quietly) {
  if (r) bring(r, quietly);
  if (selected === r && r) return;
  selected = r;
  for (const q of receivers) {
    q.el.classList.toggle('sel', q === r);
    q.probe.classList.toggle('sel', q === r);
    dress(q);
  }
  if (r) raise(r);
  tell();
}
let told = '';
/** Say where the selected receiver is, when that has changed. */
function tell() {
  const words = selected ? `Receiver ${selected.id}, ${+(selected.f / 1000).toFixed(5)} megahertz, ${selected.mode}` : '';
  if (words && words !== told) say(words);
  told = words;
}

function drop(r) {
  unlink(r);
  r.gone = true;
  if (wholeOne() === r) leaveWhole();
  const inside = r.el.contains(document.activeElement);
  stopListening(r);
  takeAway(r);
  r.probe.remove();
  receivers = receivers.filter((q) => q !== r);
  setReceivers(receivers);
  spread();
  pick(receivers[0] ?? null, true);
  placeAll();
  mixAll();
  save();
  if (inside) (selected?.q('.nm') ?? $('scope')).focus({ preventScroll: true });
}

/** Show a changed receiver, tell the server, and remember it. */
function changed(r) { showWindow(r); retune(r); tellLink(r); mixAll(); placeAll(); save(); if (r === selected) tell(); }

export function tune(r, f, follow) {
  if (r.lock) { toast(`Receiver ${r.id} is locked. Use its stick button to unlock it.`); return showWindow(r); }
  f = clamp(f, station.band.lo, station.band.hi);
  if (Math.abs(f - r.f) > .02) endLine(r.list.at(-1));
  r.f = f;
  r.replaying = 0;
  r.unread = '';
  spread();
  changed(r);
  if (follow && !inView(f)) center(f);
}

/** Another mode has other controls, and so another size. */
function become(r, name) {
  Object.assign(r, { mode: name, bw: MODES[name].bw, list: [], talker: '', digital: !!MODES[name].digital, reads: reads(name) });
  Object.assign(r, plainSize(r), { extra: r.more ? drawer(r) : 0 });
}

/** Take a receiver to a signal in a mode of its own, with what was in the window for another. */
function turnTo(r, mode, f) {
  const other = mode !== r.mode;
  if (other) { become(r, mode); r.quiet = mode === 'FM'; r.pic = null; r.q('.tx').replaceChildren(); place(r); }
  tune(r, f);
  if (other) begin(r);
}

/** Another program tuned the receiver it was given. */
function steered({ id, spec }) {
  const r = receivers.find((q) => q.linked === id), f = spec.freq_hz / 1000;
  if (!r || f < station.band.lo || f > station.band.hi) return;
  if (r.lock) return tellLink(r); // it stays, and the program hears so
  const mode = kindOf(r) === spec.mode ? r.mode : Object.keys(MODES).find((m) => MODES[m].mode === spec.mode);
  if (!mode) return;
  if (mode !== r.mode) { become(r, mode); r.pic = null; r.q('.tx').replaceChildren(); }
  if (Math.abs(f - r.f) > .02) endLine(r.list.at(-1));
  r.f = f;
  r.bw = limitWidth(r, (oneSided(mode) ? Math.max(Math.abs(spec.low_hz), Math.abs(spec.high_hz)) : spec.high_hz - spec.low_hz) / 1000);
  r.replaying = 0;
  spread(); place(r); changed(r);
  if (!inView(f)) center(f);
}
onOtherLine(() => { for (const r of receivers) if (canStereo(r)) { showWindow(r); retune(r); } });
connectLinks(steered, () => { for (const r of receivers) showWindow(r); });

/** Voices sit left to right in your headphones in the same order as on the waterfall, unless you place one yourself. */
const SEATS = [[0], [-.6, .6], [-.85, 0, .85], [-1, -.35, .35, 1]];
function spread() {
  const voices = receivers.filter((r) => !r.reads && !r.panned).sort((a, b) => a.f - b.f), n = voices.length;
  voices.forEach((r, i) => { r.pan = SEATS[n - 1]?.[i] ?? -1 + 2 * i / (n - 1); showLevels(r); });
}

let wider = null; // the view before going near a receiver
/** Go near a receiver on the waterfall, or from there back to what was in view before. */
function goNear(r) {
  const band = station.band.id;
  if (isNear(r)) { const back = wider; wider = null; return back?.band === band ? glide(back.lo, back.w) : wholeBand(); }
  // From one receiver to the next, the way back stays the one to the wider view.
  if (!receivers.some(isNear) || wider?.band !== band) wider = { band, ...goal() };
  const { lo, w } = nearby(r);
  glide(lo, w);
}

/** Everything a window's controls can do. */
function actions(r) {
  const act = {
    pick: () => pick(r),
    done: () => { showWindow(r); save(); },
    remove: () => { drop(r); toast(`Removed ${r.mode} at ${mhz(r.f)}`, () => add({ ...keep(r), linked: null, list: r.list, old: r.old })); },
    roll: () => small.matches ? goWhole(r) : roll(r),
    expand: () => act.roll(),
    whole: () => goWhole(r),
    grab: () => { leaveWhole(); setGrab(true); },
    restore: () => { r.icon = false; place(r); root(r); showWindow(r); },
    more: () => {
      r.more = !r.more;
      r.shade = false;
      r.extra = r.more ? drawer(r) : 0;
      r.h += r.more ? drawer(r) : -drawer(r);
      if (small.matches) { place(r); showWindow(r); return save(); }
      // It may have to move up to fit. Closing the controls brings it back, unless it was moved since.
      const y = r.y;
      if (!r.more && r.lifted?.to === y) r.y = r.lifted.from;
      place(r);
      r.lifted = r.more && r.y !== y ? { from: y, to: r.y } : null;
      showWindow(r); save();
    },
    near: () => { leaveWhole(); goNear(r); },
    mute: () => { r.mute = !r.mute; changed(r); },
    solo: () => { r.solo = !r.solo; if (r.solo) r.mute = false; changed(r); },
    quiet: () => { r.quiet = !r.quiet; changed(r); },
    stereo: () => {
      if (onMobileData()) return toast('This stays in mono, to save your data.');
      r.stereo = !wantsStereo(r);
      changed(r);
    },
    whistle: () => { r.fx.whistle = !r.fx.whistle; changed(r); },
    captions: () => { r.nocc = !r.nocc; showWindow(r); retune(r); save(); },
    look: (look) => {
      const before = lookRoom(r);
      r.look = look;
      if (!r.reads) store.look = look;
      r.h += lookRoom(r) - before;
      place(r); showWindow(r); save();
    },
    home: () => { place(r); showWindow(r); },
    link: () => toggleLink(r).then(save),
    share: () => share(r, isLive() ? null : playhead()),
    again: () => hearAgain(r),
    log: () => addLogEntry({ d: day(live()), t: utc(live()), f: mhz(r.f), m: r.mode, n: '' }),
    bookmark: () => keepThis(r),
    tape: () => {
      if (taped(r.rid) != null) return stopTape(r.rid);
      const name = `${mhz(r.f)} ${r.mode}`;
      startTape(r.rid, (file, since) => {
        if (!file) return toast('There was no sound to save.');
        const link = el('a');
        link.href = URL.createObjectURL(file);
        link.download = `${name} ${new Date(since).toISOString().slice(0, 16).replace('T', ' ').replace(':', '')} UTC.wav`;
        link.click();
        setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
        toast(`Saved ${name}.`);
      });
      showStatus(r);
    },
    clear: () => { r.openedAt = 0; r.list = []; r.old = null; r.pic = null; r.q('.tx').replaceChildren(); showStatus(r); },
    clarity: (v) => { r.fx = clarity(v); changed(r); },
    level: (key, v) => {
      if (key === 'vol') r.vol = v;
      else if (key === 'pan') { r.pan = v / 100; r.panned = true; } else { r.fx[key] = v; r.fx.clarity = -1; showLevels(r); retune(r); }
      mixAll();
      save();
    },
    autoPlace: () => { r.panned = false; spread(); mixAll(); save(); },
    filter: (bw) => { r.bw = limitWidth(r, bw); changed(r); },
    nudge: (d) => { const s = MODES[r.mode].step; tune(r, Math.round(r.f / s + d) * s, true); },
    tune: (f) => tune(r, f),
    slide: (f) => tune(r, snap(r.mode, f, 6)?.f ?? settle(r.mode, f, 8)),
    jump: (f, near) => tune(r, signals().find((s) => modeFor(s) === r.mode && Math.abs(s.f - f) < near)?.f ?? f),
    typed: (words) => {
      const b = station.band, all = readings(words), here = all.find(({ f }) => f >= b.lo && f <= b.hi);
      if (here) goTo(here.f, here.mode, r);
      r.q('.fr').value = mhz(r.f);
      if (here) return;
      // On another band only Go to can take the radio there, after a click.
      if (!openGoTo(words, true)) toast(`${b.name} covers ${b.lo / 1000} to ${b.hi / 1000} MHz.`);
    },
    mode: (name) => {
      become(r, name);
      if (!r.lock) r.f = snap(name, r.f, 6)?.f ?? r.f;
      spread(); place(r); changed(r); act.clear(); begin(r);
    },
    move: (s, dx, dy) => { r.x = s.x + dx; r.y = s.y + dy; place(r, true); },
    resize: (s, dx, dy) => { grow(r, s, dx, dy); closeUp(r); },
  };
  return act;
}

/** Replay the last seconds, or go back to live if that is going on. */
export function hearAgain(r = selected) {
  if (!r) return;
  if (!isOn()) return toast('Press Listen first.');
  showStatus(r); // a replay may have ended while nobody looked
  if (r.replaying) endReplay(r); else again(r, 10);
  r.replaying = r.replaying ? 0 : performance.now();
  showStatus(r);
}

// ---------- opening by pointing ----------
/** What people normally use at a frequency, for when no signal is known there. */
function usualMode(f) {
  if (f > 30_000) return 'FM';
  return station.band.segments.filter((s) => s[0] <= f).at(-1)?.[1] === 'Morse' ? 'CW' : f < 10_000 ? 'LSB' : 'USB';
}
/** Where a click on empty band goes. */
export const landing = (f) => settle(selected?.mode ?? usualMode(f), f);
/** Point at a signal and it opens in the right mode. On empty band, the selected receiver tunes there, or to `to`. */
export function openAt(f, to = f, y) {
  const s = under(f), mode = s && modeFor(s);
  if (mode) return openSignal(s, false, y);
  if (selected) tune(selected, to); else add({ mode: usualMode(f), f: to, clicked: y });
  save();
}
/** Open a signal. With `heard` it can be heard whatever it is. Otherwise text opens muted, except for
 *  Morse while no voice is on. `y` is where on the band somebody clicked for it. */
export function openSignal(s, heard, y) {
  const mode = modeFor(s), old = receivers.find((r) => Math.abs(r.f - s.f) < .08), spare = isFull() && [selected, ...receivers].find(isFree);
  const sound = (heard || mode === 'CW' && !receivers.some((r) => r !== spare && !r.reads && !r.mute)) && { mute: false };
  if (old) {
    old.icon = false;
    if (heard && old.mute) { old.mute = false; mixAll(); }
    place(old); showWindow(old); pick(old);
  } else {
    // the page stays where it is: people want to see it open on the band
    spare ? moveTo(spare, mode, s.f, sound) : add({ mode, f: s.f, clicked: y, ...sound });
  }
  save();
}
/** Open what somebody chose at the front door, as the only thing to be heard. It takes the receiver of an
 *  earlier choice if nobody has touched that since, so coming back often doesn't fill the band. */
export function openChoice(s) {
  const last = receivers.find((r) => r.door != null && Math.abs(r.f - r.door) < .08 && isFree(r));
  const back = last && !receivers.some((r) => Math.abs(r.f - s.f) < .08) ? moveTo(last, modeFor(s), s.f, { mute: false }) : null;
  if (back) hideToast(); else openSignal(s, true);
  const chosen = receivers.find((r) => Math.abs(r.f - s.f) < .08);
  if (!chosen) return;
  if (back || !receivers.some((r) => r !== chosen && r.door != null)) chosen.door = chosen.f;
  hearOnly(chosen);
}
/** Mute all but one, with a way back. `undoMove` belongs to a receiver that was moved for it. */
function hearOnly(chosen, undoMove) {
  Object.assign(chosen, { mute: false, solo: false });
  const others = receivers.filter((r) => r !== chosen && (r.solo || !r.mute)), were = others.map((r) => [r, r.mute, r.solo]);
  for (const r of others) { Object.assign(r, { mute: true, solo: false }); showWindow(r); }
  showWindow(chosen);
  mixAll();
  save();
  const muted = !others.length ? '' : others.length > 1 ? 'Your other receivers are muted' : 'Your other receiver is muted';
  if (muted || undoMove) toast([undoMove && `Moved receiver ${chosen.id}`, muted].filter(Boolean).join('. '), () => {
    undoMove?.();
    for (const [r, mute, solo] of were) if (receivers.includes(r)) { Object.assign(r, { mute, solo }); showWindow(r); }
    mixAll();
    save();
  });
}
/** Open what a link leads to, exactly there and in that mode, as the only thing to be heard. */
export function openShared({ f, mode }) {
  const old = receivers.find((r) => r.mode === mode && Math.abs(r.f - f) < .08), spare = !old && isFull() && [selected, ...receivers].find(isFree);
  const undoMove = spare ? take(spare, mode, f, { mute: false }) : null, r = old ?? (spare || add({ mode, f, mute: false }));
  if (!r) return null; // everything is in use, and add said so
  r.icon = false;
  place(r);
  pick(r);
  hearOnly(r, undoMove);
  return r;
}
/** Whether a receiver can be taken somewhere else without spoiling anything. */
const isFree = (r) => r && !r.lock && !r.pic && taped(r.rid) == null && !isLinked(r);
/** With all receivers in use, one of them goes to the signal instead. */
function moveTo(r, mode, f, sound) {
  toast(`Moved receiver ${r.id}`, take(r, mode, f, sound));
  return r;
}
/** Take it there, and return what brings it back. */
function take(r, mode, f, sound) {
  const before = { ...keep(r), list: r.list, old: r.old, reads: r.reads, digital: r.digital, extra: r.extra };
  Object.assign(r, { icon: false, mute: reads(mode) && !MODES[mode].heard, ...sound });
  turnTo(r, mode, f);
  pick(r);
  return () => {
    if (!receivers.includes(r)) return;
    endLine(r.list.at(-1));
    Object.assign(r, before, { replaying: 0, unread: '', pic: null, talker: '' });
    r.q('.tx').replaceChildren();
    spread(); place(r); changed(r); addRow(r);
  };
}
/** Take the strongest free signal for a mode, from the Modes window. */
export function openMode(mode, f) {
  const s = f == null ? signals().filter((q) => modeFor(q) === mode && !isOpenAt(q.f, .05)).sort((a, b) => b.snr - a.snr)[0] : snap(mode, f);
  if (!s && f != null) f = settle(mode, f);
  const known = usual(mode).find((q) => !isOpenAt(q, .05));
  const r = add({ mode, f: s?.f ?? f ?? known ?? view.lo + view.w / 2, shade: !reads(mode) });
  if (!r) return;
  if (!inView(r.f)) center(r.f);
  if (!s && f == null && !known) toast(`No free ${mode} signal on ${station.band.name}, so it's at the center of the view.`);
  save();
}
/** Take a receiver to a frequency on this band, in another mode if there is one to it, or open one there. */
export function goTo(f, mode, r = selected) {
  if (mode && !available().includes(mode)) return toast(`${mode} can't be read on this station.`);
  if (!r) add({ mode: mode ?? usualMode(f), f }); else if (mode && !r.lock) turnTo(r, mode, f); else tune(r, f, true);
  if (!inView(f)) center(f);
  save();
}
/** Open a bookmark, or go to it if it is open already. */
export function openMark({ f, mode }) {
  const old = receivers.find((r) => r.mode === mode && Math.abs(r.f - f) < .05);
  if (old) { old.icon = false; place(old); showWindow(old); pick(old); } else if (!add({ mode, f })) return;
  if (!inView(f)) center(f);
  save();
}

/** From the log: go to where something was decoded, in a receiver that is on it already or in a new one. */
export function openHeard({ decoder, f }) {
  // One signal out of the many that a skimmer reads is heard best by itself.
  const mode = { cwskim: 'CW', rttyskim: 'RTTY' }[decoder] ?? Object.keys(MODES).find((m) => MODES[m].decoder === decoder);
  const old = receivers.find((r) => (mode ? r.mode === mode : r.digital) && covers(r, f));
  if (old) { old.icon = old.shade = false; place(old); showWindow(old); pick(old); } else if (mode) {
    const dial = usual(mode).find((d) => covers({ mode, f: d, bw: MODES[mode].bw }, f));
    if (!add({ mode, f: dial ?? f, shade: false })) return;
  }
  if (!inView(f)) center(f);
  save();
}

/** People talking now that no receiver of ours is on, going up the band. */
const talkers = () => best(isVoice).filter((s) => !receivers.some((q) => Math.abs(q.f - s.f) < (isVoice(q.mode) ? .6 : .1))).sort((a, b) => a.f - b.f);
let visited = []; // where Find a voice and Scan have been on this round
/** The next one up the band and around: first everybody who is clear, then the weak ones, then from the start. */
function nextTalker(from) {
  const all = talkers();
  if (from && !visited.includes(from)) visited.push(from);
  const up = (list) => list.find((s) => s.f > from) ?? list[0], fresh = all.filter((s) => !visited.some((f) => Math.abs(f - s.f) < .6));
  if (fresh.length) return up(fresh.filter(isClear)) ?? up(fresh);
  visited = from ? [from] : [];
  return up(all.filter(isClear)) ?? up(all);
}
/** Jump to the next person talking, going up the band and around. Scanning does the same without a word. */
export function findVoice(quietly) {
  const r = selected && !selected.reads && !selected.lock ? selected : receivers.find((q) => !q.reads && !q.lock);
  const s = nextTalker(r?.f ?? 0);
  if (!s) return quietly || toast(`Nobody${receivers.length ? ' else' : ''} is talking on ${station.band.name} right now.`);
  const mode = modeFor(s);
  if (!r) { add({ mode, f: s.f }); return save(); }
  if (r.mode !== mode) { r.mode = mode; r.bw = MODES[mode].bw; }
  pick(r, quietly);
  tune(r, s.f, true);
  if (!inView(s.f)) center(s.f);
}

// ---------- scanning ----------
const LONGEST = 45_000, PATIENCE = 8000; // how long to stay, and to wait where nothing clear is heard
const HEARD_DB = 7; // on recordings the peaks of clear voices are above this every few seconds, and hum never is
let scan = null; // { f, since, heardAt, triedAt }
export const isScanning = () => !!scan;
/** Go from one conversation to the next: a while with each, and less where nobody can be made out. */
export function setScan(on) {
  scan = on ? { f: null } : null;
  visited = [];
  $('scan').setAttribute('aria-pressed', on);
  if (on) tickScan();
}
export function tickScan(now = performance.now()) {
  if (!scan) return;
  const r = selected;
  if (scan.f != null && (!r || Math.abs(r.f - scan.f) > .3)) return stopScan(); // tuned by hand: that is what they want to hear
  if (r?.heard?.active && r.heard.snr >= HEARD_DB && now - r.heard.since < 1500) scan.heardAt = now;
  if (scan.f != null && (now - scan.since < LONGEST && now - scan.heardAt < PATIENCE || now - scan.triedAt < 1000)) return;
  scan.triedAt = now;
  findVoice(true);
  if (selected && selected.f !== scan.f) scan = { f: selected.f, since: now, heardAt: now, triedAt: now };
}
function stopScan() { setScan(false); toast('Stopped scanning, because you tuned somewhere yourself.'); }

// ---------- the layout of each band ----------
export function clearReceivers() {
  leaveWhole();
  if (scan) scan.f = null;
  visited = [];
  ready = false;
  for (const r of receivers) { stopListening(r); r.el.remove(); r.probe.remove(); }
  receivers = [];
  selected = null;
  setReceivers(receivers);
}
/** Put a band's windows back. Returns false on a first visit. */
export function restoreLayout() {
  const kept = store.layouts[station.band.id];
  ready = true;
  if (!Array.isArray(kept)) return false;
  byItself(() => { for (const o of kept.slice(0, station.maxReceivers)) if (o && o.f >= station.band.lo && o.f <= station.band.hi) add(o); });
  return true;
}
export const rememberLayout = () => { if (station.band && ready) store.layouts[station.band.id] = receivers.map(keep); };
/** On a first visit, open what the owner chose, or the best text signal and the best to listen to.
 *  Returns false when there is nothing yet. */
export function openFirst() {
  const { opens } = station.band;
  if (opens) return !!byItself(() => add(opens));
  const text = best((m) => reads(m) && m !== 'CW')[0] ?? chart(), sound = best(isVoice)[0] ?? best((m) => m === 'AM' || m === 'WFM')[0];
  byItself(() => { for (const s of [text, sound]) if (s && !isOpenAt(s.f)) add({ mode: modeFor(s), f: s.f }); });
  return !!(text || sound);
}
export const tidyWindows = () => { tidy((r) => Object.assign(r, plainSize(r))); for (const r of receivers) closeUp(r); };

export function drawTags() { for (const r of receivers) showTag(r); }
export function redrawWindows() { for (const r of receivers) { place(r); showWindow(r); } }
export function tickCloseUps(now) { for (const r of receivers) closeUp(r, now); tickLooks(now); tickWhole(now); }
// What was decoded before we came may arrive after a window has opened.
export function tickStatus() { for (const r of receivers) { recall(r); showStatus(r); } }
