// The listener's own receivers: opening, tuning, arranging and removing them.
import { metPage } from './first.js';
import { MODES, available, isMode, isVoice, kindOf, modeFor, modeNames, oneSided, pass, reads, usual } from './modes.js';
import { again, endReplay, mixAll, retune, startListening, stopListening } from './link.js';
import { connectLinks, isLinked, tellLink, toggleLink, unlink } from './link-out.js';
import { ONLY_OURS, aboutToChoose, chooseWay, isElsewhere, isOffered, onPlaces } from './elsewhere.js';
import { isOn, secondsBehind, startTape, stopTape, taped } from './audio.js';
import { keepThis } from './bookmarks.js';
import { isLive, playhead } from './clock.js';
import { endLine, heard } from './heard.js';
import { addLogEntry } from './logbook.js';
import { onLine } from './pictures.js';
import { readings } from './frequencies.js';
import { openSettings } from './open-settings.js';
import { openGoTo } from './go-to.js';
import { best, chart, isAtEdge, isClear, settle, signals, snap, under } from './signals.js';
import { share } from './share.js';
import { station, store, save, beforeSave, theBand } from './state.js';
import { canStereo, onMobileData, onOtherLine, wantsStereo } from './stereo.js';
import { TOP, at, center, glide, goal, inView, view, wholeBand, width } from './view.js';
import { lookRoom } from './looks.js';
import { tickLooks } from './look-picker.js';
import { setGrab } from './grab.js';
import { goWhole, leaveWhole, tickWhole, wholeOne } from './whole.js';
import { dockable, isDocked, movable, toFront } from './dock.js';
import { connectThemes, dress, roll } from './themes.js';
import { bring, setupSheet } from './sheet.js';
import { endHeld, endHold } from './hold.js';
import { askAboutMode } from './ask-help.js';
import { grow, hang, homeOf, inOrder, inTalk, place, placeAll, raise, setReceivers, spot, tall, tidy, unroll, wide } from './windows.js';
import { addRow, forgetReader, wipe } from './reader.js';
import { attach, buildWindow, clarity, firstClarity, closeUp, drawer, isNear, layTags, limitWidth, nearby, plainSize, showLevels, showOthers, showStatus, showTag, showWindow, tabOf } from './receiver-window.js';
import { $, calm, clamp, coarse, el, keysOf, mhz, day, say, small, toast, utcSeconds, isThing } from './util.js';
import type { Docked } from './dock.js';
import type { Entry } from './heard.js';
import type { Linkable } from './link-out.js';
import type { Listener } from './link.js';
import type { LookName } from './looks.js';
import type { ModeName } from './modes.js';
import type { Picture, Pictured } from './pictures.js';
import type { LinksChosen, Play } from './protocol-types.js';
import type { Reader } from './reader.js';
import type { Bar, Tab, Tag } from './receiver-window.js';
import type { Heard } from './share.js';
import type { Signal } from './signals.js';
import type { KeptLayout } from './state.js';
import type { View } from './view.js';
import type { AnyWindow, ReceiverWindow } from './windows.js';

/** A receiver of the listener's, with its window and its tag. What it is as a Listener and what the windows keep on it is
 *  written there; this is what this module, receiver-window.ts and reader.ts add. An `interface`, as ReceiverWindow is. */
export interface Receiver extends ReceiverWindow, Linkable, Pictured {
  /** Which it is, from 0 on: that gives its letter, its color and the row of its tag. */
  i: number,
  id: string, el: HTMLElement, color: string, acts: Acts, probe: Tag,
  // These it always has.
  mute: boolean, solo: boolean, quiet: boolean, digital: boolean, more: boolean, shade: boolean, tab: Tab, extra: number,
  /** It was given its place between left and right by hand. */
  panned?: boolean | undefined,
  /** How much longer its window is for the list of other places, in pixels. */
  room?: number,
  /** Where it was before "All controls" moved it up. */
  lifted?: { from: AnyWindow['y'], to: AnyWindow['y'] } | null,
  /** Where on the screen somebody clicked to open it, from the top. */
  clicked?: number | undefined,
  /** What was read in it, oldest first, and which of that is from before it was opened. */
  list: Entry[], old: Set<Entry> | null,
  /** Since when it reads here, or 0 if nothing from before belongs here, and why it can't, or ''. */
  openedAt: SignalMs, unread: string,
  /** When its talker was named last, and since when it replays, or 0. */
  talkedAt: ClockMs, replaying: ClockMs,
  /** The picture it receives now. */
  pic: Picture | null,
  reader: Reader,
  /** The line in its list between what was there before and what came since. */
  cut?: HTMLElement,

  // What receiver-window.ts keeps.
  digits: ReturnType<typeof import('./digits.js').byDigit>, pump: ReturnType<typeof import('./pump.js').pump>,
  /** Whether the view is close to it, and which part of the screen it lights, in percent. */
  closeBy?: boolean, lit?: [from: number, to: number] | null,
  /** Decibels over the noise, by its picture. */
  level?: number,
  meter?: { peak: number, at: ClockMs, said: string },
  /** A signal where charts are sent: since when, when last, and whether that was long enough. */
  sensed?: { f: Khz, since: ClockMs, last: ClockMs, sure: boolean },
}
/** What its controls do, and others in their place. */
export type Acts = Record<'pick' | 'done' | 'remove' | 'roll' | 'expand' | 'whole' | 'grab' | 'restore' | 'more' | 'addPlace' | 'near' | 'about' | 'mute' | 'solo' | 'quiet' | 'stereo' | 'whistle'
  | 'captions' | 'home' | 'link' | 'share' | 'again' | 'log' | 'bookmark' | 'tape' | 'clear' | 'autoPlace', () => void> & {
  /** The list of other places takes so many pixels. */
  room: (px: number) => void,
  elsewhere: (play: Play | null) => void,
  tab: (tab: Tab) => void, look: (look: LookName) => void, mode: (name: ModeName) => void,
  clarity: (v: number) => void, level: (key: Bar, v: number) => void,
  filter: (bw: Khz) => void,
  /** By so many steps of its mode. */
  nudge: (d: number) => void,
  /** To this frequency; the same if it is on the band; to what is near there; and to a signal there that is no farther off than `near`. */
  tune: (f: Khz) => void, byDigit: (f: Khz) => void, slide: (f: Khz) => void, jump: (f: Khz, near: Khz) => void,
  /** What was typed into its field. */
  typed: (words: string) => void,
  resize: (from: { w: number, h: number }, dx: number, dy: number) => void,
};
/** What the browser keeps of it. */
type KeptField = 'f' | 'mode' | 'bw' | 'vol' | 'pan' | 'mute' | 'more' | 'tab' | 'shade' | 'icon' | 'lock' | 'big' | 'fx' | 'quiet' | 'stereo' | 'panned' | 'nocc' | 'linked' | 'look' | 'x' | 'y' | 'w' | 'h' | 'low' | 'dock';
export type KeptReceiver = { [K in KeptField]: Receiver[K] };
/** What comes back of that. Of the cleaning some may be missing. */
type KeptValue<K extends KeptField> = K extends 'fx' ? Partial<Receiver['fx']> : NonNullable<Receiver[K]>;
/** What to open: a mode and a frequency, and what else shall not be as usual. Without a mode there is nothing to open. */
export type Wanted = { mode: ModeName | null, f: Khz, list?: Entry[], old?: Set<Entry> | null, clicked?: number | undefined }
  & { [K in Exclude<KeptField, 'mode' | 'f' | Loose>]?: KeptValue<K> } & { [K in Loose]?: Receiver[K] | undefined };
/** A receiver before buildWindow() has given it the rest. */
type Begun = Omit<Receiver, 'el' | 'q' | 'probe' | 'acts' | 'digits' | 'pump' | 'reader' | 'close' | 'extra' | Loose> & { [K in Loose]?: Receiver[K] | undefined };
type Loose = 'tab' | 'w' | 'h' | 'icon' | 'lock' | 'big' | 'stereo' | 'panned' | 'nocc' | 'linked' | 'look' | 'x' | 'y' | 'low' | 'dock';
/** A signal to hear, and the mode to hear it `as` if that isn't the usual one. */
type Choice = Signal & { as?: ModeName };
/** Whether it shall be heard where it goes, or as it was. */
type Sound = { mute: false } | false;
/** `heardAt` is when somebody was clear there last, and `triedAt` when it looked for the next one. */
type Scan = { f: Khz | null, since: ClockMs, heardAt: ClockMs, triedAt: ClockMs, among: (() => Choice[]) | undefined };

const REPLAY = 10; // seconds
const longer = (): number => coarse.matches ? 162 : 114; // pixels
const COLORS = ['#ffa24a', '#86cbff', '#ffe071', '#ff9fc6', '#ff8371', '#cdb8ff'];
const COUNT = ['No', 'One', 'Two', 'Three', 'Four', 'Five', 'Six'];
const isFlag = (v: unknown): v is boolean => typeof v === 'boolean', isWord = (v: unknown): v is string => typeof v === 'string', isNumber = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const isSize = (v: unknown): v is [number, number] => Array.isArray(v) && v.length === 2 && v.every(isNumber);
const isTab = (v: unknown): v is Tab => isWord(v) && tabOf(v) === v, isDock = (v: unknown): v is Docked => isThing(v); // dock.ts looks at it
const isFx = (v: unknown): v is KeptValue<'fx'> => isThing(v) && ['noise', 'tone', 'level', 'clarity'].every((k) => !(k in v) || isNumber(v[k])) && (!('whistle' in v) || isFlag(v.whistle)); // what it lacks is as usual
/** What the browser keeps of a receiver, and how each has to be to count when it comes back. */
const KEPT: { [K in KeptField]: (v: unknown) => v is KeptValue<K> } = {
  f: isNumber, mode: isMode, bw: isNumber, vol: isNumber, pan: isNumber, mute: isFlag, more: isFlag, tab: isTab, shade: isFlag, icon: isFlag, lock: isFlag, big: isSize, fx: isFx, quiet: isFlag,
  stereo: isFlag, panned: isFlag, nocc: isFlag, linked: isWord, look: isWord, x: isNumber, y: isNumber, w: isNumber, h: isNumber, low: isFlag, dock: isDock,
};

export let receivers: Receiver[] = [];
export let selected: Receiver | null = null;
export const isOpenAt = (f: Khz, near: Khz = .08): boolean => receivers.some((r) => Math.abs(r.f - f) < near);
/** Other places it is heard from are never kept, nor the room their list takes. */
const keep = (r: Receiver): KeptReceiver => ({ ...Object.fromEntries(keysOf(KEPT).map((k) => [k, r[k]])) as KeptReceiver, // KEPT has just these
  h: r.h - (r.room ?? 0), ...homeOf(r) });
/** Somebody may have changed what is stored, or an older page has written it. */
const readKept = (o: KeptLayout[number]) => Object.fromEntries(keysOf(KEPT).filter((k) => KEPT[k](o[k])).map((k) => [k, o[k]])) as { [K in KeptField]?: KeptValue<K> }; // each was looked at

setupSheet((r) => r.acts.pick(), (r) => goWhole(r));
connectThemes({ selected: () => selected, place, grow, movable, redraw: (w) => { for (const r of receivers) if (r === w) { showTag(r); closeUp(r); } } });
beforeSave(() => { if (station.band && ready) store.layouts[station.band.id] = receivers.map(keep); });
let putBack = false;
/** Open what nobody asked for just now, which must not push away what lies in a phone's tray. */
function byItself<T>(act: () => T): T { putBack = true; try { return act(); } finally { putBack = false; } }
let ready = false; // nothing is saved for a band until its old layout is back

const isFull = (): boolean => receivers.length >= Math.min(station.maxReceivers, 26);
/** Open a receiver. `o` needs a mode and a frequency; anything else overrides the defaults. */
export function add(o: Wanted): Receiver | null {
  const most = Math.min(station.maxReceivers, 26);
  if (isFull()) {
    toast(`${COUNT[most] ?? most} ${most === 1 ? 'receiver is' : 'receivers are'} running. Remove one to add another.`);
    return null;
  }
  const { mode } = o;
  if (!isMode(mode) || !Number.isFinite(o.f)) return null;
  if (!putBack) endHold('receiver');
  let i = 0;
  while (receivers.some((r) => r.i === i)) i++;
  const writes = reads(mode);
  const r: Receiver = {
    bw: MODES[mode].bw, vol: 70, pan: 0, mute: writes && !MODES[mode].heard, solo: false, more: false, shade: false, look: writes ? 'waterfall' : store.look, quiet: mode === 'FM', digital: !!MODES[mode].digital, list: [], old: null, pic: null, openedAt: 0, talkedAt: 0, replaying: 0, unread: '', ...o,
    mode, fx: { ...firstClarity(mode), ...o.fx }, reads: writes, i, id: String.fromCharCode(65 + i), color: COLORS[i % COLORS.length]!, // there are some
  } satisfies Begun as Receiver; // buildWindow() gives it the rest
  r.tab = tabOf(o.tab);
  r.bw = limitWidth(r, r.bw);
  if (!(r.w > 0 && r.h > 0)) Object.assign(r, plainSize(r));
  // A layout from before there were captions and tools has no room for them.
  r.h = Math.max(r.h, plainSize(r).h);
  // One from when all controls stood below each other is taller than it has to be.
  if (r.more && o.h && !o.tab && !r.reads) r.h = Math.max(r.h - longer(), plainSize(r).h);
  r.extra = r.more ? drawer(r) : 0;
  // Nor has one from before there was a magnifier; narrower ones were made so by hand.
  if ((coarse.matches || r.w >= 290) && !small.matches) r.w = Math.max(r.w, plainSize(r).w);
  if (r.x == null && !small.matches && !inOrder()) Object.assign(r, spot(wide(r), tall(r), null, r.f)); else hang(r);
  buildWindow(r, actions(r));
  dockable(r, r.acts.pick);
  attach(r);
  receivers.push(r);
  r.onDecoded = ({ payload: p, at_ms }, entry) => {
    if (p.type === 'message' && !r.reads) { r.talker = p.text; r.talkedAt = performance.now(); showStatus(r); } else if (entry) addRow(r, entry);
    else if (p.type === 'picture') onLine(r, p, at_ms);
  };
  r.onStopped = r.onOpened = () => showStatus(r);
  r.onElsewhere = () => { showLevels(r); showOthers(r); showStatus(r); mixAll(); };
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
function root(r: Receiver): void {
  if (small.matches || r.x == null || r.y == null) return;
  const x = clamp(at(r.f), 0, 100) / 100 * width(), y = r.clicked == null ? r.y + 15 : r.clicked - TOP;
  r.el.style.transformOrigin = `${x - r.x}px ${y - r.y}px`;
  r.el.classList.add('rooted');
}
function takeAway(r: Receiver): void {
  if (small.matches || calm.matches || r.icon || isDocked(r)) return r.el.remove();
  root(r);
  r.el.inert = true;
  r.el.classList.remove('sel');
  r.el.classList.add('leaving');
  // However long the browser takes for it: a timer would end it before a busy one had shown any of it.
  Promise.allSettled(r.el.getAnimations().map((a) => a.finished)).then(() => r.el.remove());
}

const MOST_BEFORE = 30;
/** Which mode hears by itself what a decoder reads among many. */
const ONE_OF = new Map<string, ModeName>([['cwskim', 'CW'], ['rttyskim', 'RTTY'], ['pskskim', 'PSK31'], ['psk63skim', 'PSK63']]);
/** What a window that writes begins with: the last lines already decoded where it listens now. */
function begin(r: Receiver): void {
  r.openedAt = playhead();
  r.list = [];
  r.old = null;
  recall(r);
}
function recall(r: Receiver): void {
  if (!r.reads || r.pic || r.list.length || !(r.openedAt > 0)) return;
  const decoder = MODES[r.mode].decoder, many = [...ONE_OF].find(([, m]) => MODES[m].decoder === decoder)?.[0];
  // Of all that is read around it only its own signal belongs here.
  const lines = heard().filter((e) => e.ms < r.openedAt && (e.decoder === decoder ? covers(r, e.f) : e.decoder === many && Math.abs(e.f - r.f) <= Math.max(.04, r.bw / 6))).sort((a, b) => a.ms - b.ms).slice(-MOST_BEFORE);
  if (!lines.length) return;
  lines.forEach(endLine);
  r.list = lines;
  r.old = new Set(lines);
  addRow(r);
}
/** Whether something at `f` is in what a receiver hears. */
function covers(r: Pick<Listener, 'mode' | 'f' | 'bw'>, f: Khz): boolean {
  const [lo, hi] = pass(r), wide = (MODES[r.mode].wide ?? 0) / 2;
  return f >= Math.min(lo, r.f - wide) - .05 && f <= Math.max(hi, r.f + wide) + .05;
}

/** Select a receiver. On a phone it also comes up in the tray, unless it's done `quietly`. */
export function pick(r: Receiver | null, quietly?: boolean): void {
  if (r && !quietly && wholeOne() && wholeOne() !== r) leaveWhole(); // or it would come up behind that one
  if (r && !quietly) endHeld('door', 'receiver');
  if (r) bring(r, quietly);
  if (r && !quietly) toFront(r);
  if (selected === r && r) return;
  selected = r;
  for (const q of receivers) {
    q.el.classList.toggle('sel', q === r);
    q.probe.classList.toggle('sel', q === r);
    dress(q);
  }
  if (r) raise(r, quietly);
  tell();
}
let told = '';
/** Say where the selected receiver is, when that has changed. */
function tell(): void {
  const words = selected ? `Receiver ${selected.id}, ${+(selected.f / 1000).toFixed(5)} megahertz, ${selected.mode}` : '';
  if (words && words !== told) say(words);
  told = words;
}

function drop(r: Receiver): void {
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
function changed(r: Receiver): void { showWindow(r); retune(r); tellLink(r); mixAll(); placeAll(); save(); if (r === selected) tell(); }

function unlock(r: Receiver): void {
  if (!receivers.includes(r)) return;
  r.lock = false;
  dress(r);
  toast(`Receiver ${r.id} is unlocked`);
  save();
}
export function tune(r: Receiver, f: Khz, follow?: boolean): void {
  if (r.lock) { toast(`Receiver ${r.id} is locked to ${mhz(r.f)}.`, () => unlock(r), undefined, 'Unlock'); return showWindow(r); }
  f = clamp(f, theBand().lo, theBand().hi);
  if (Math.abs(f - r.f) > .02) endLine(r.list.at(-1));
  r.f = f;
  r.replaying = 0;
  r.unread = '';
  spread();
  changed(r);
  if (follow && !inView(f)) center(f);
}

/** Another mode has other controls, and so another size. */
function become(r: Receiver, name: ModeName): void {
  Object.assign(r, { mode: name, bw: MODES[name].bw, list: [], talker: '', digital: !!MODES[name].digital, reads: reads(name) } satisfies Partial<typeof r>);
  Object.assign(r, plainSize(r), { room: 0, extra: r.more ? drawer(r) : 0 } satisfies Partial<typeof r>);
}
/** Make a window longer. It may have to move up to fit. Shorter again it comes back, unless it was moved since. */
function stretch(r: Receiver, by: number): void {
  const from = r.lifted && r.lifted.to === r.y ? r.lifted.from : r.y;
  Object.assign(r, { y: from, h: r.h + by } satisfies Partial<typeof r>);
  place(r);
  r.lifted = r.y !== from ? { from, to: r.y } : null;
}

/** Take a receiver to a signal in a mode of its own, with what was in the window for another. */
function turnTo(r: Receiver, mode: ModeName, f: Khz): void {
  const other = mode !== r.mode;
  if (other) { become(r, mode); r.quiet = mode === 'FM'; r.pic = null; wipe(r); place(r); }
  tune(r, f);
  if (other) begin(r);
}

/** Another program tuned the receiver it was given. */
function steered({ id, spec }: LinksChosen): void {
  const r = receivers.find((q) => q.linked === id), f = spec.freq_hz / 1000;
  if (!r || f < theBand().lo || f > theBand().hi) return;
  if (r.lock) return tellLink(r); // it stays, and the program hears so
  const mode = kindOf(r) === spec.mode ? r.mode : modeNames.find((m) => MODES[m].mode === spec.mode);
  if (!mode) return;
  if (mode !== r.mode) { become(r, mode); r.pic = null; wipe(r); }
  if (Math.abs(f - r.f) > .02) endLine(r.list.at(-1));
  r.f = f;
  r.bw = limitWidth(r, (oneSided(mode) ? Math.max(Math.abs(spec.low_hz), Math.abs(spec.high_hz)) : spec.high_hz - spec.low_hz) / 1000);
  r.replaying = 0;
  spread(); place(r); changed(r);
  if (!inView(f)) center(f);
}
onPlaces(() => { for (const r of receivers) showOthers(r); });
onOtherLine(() => { for (const r of receivers) if (canStereo(r)) { showWindow(r); retune(r); } });
connectLinks(steered, () => { for (const r of receivers) showWindow(r); });

/** Voices sit left to right in your headphones in the same order as on the waterfall, unless you place one yourself. */
const SEATS = [[0], [-.6, .6], [-.85, 0, .85], [-1, -.35, .35, 1]];
function spread(): void {
  const voices = receivers.filter((r) => !r.reads && !r.panned).sort((a, b) => a.f - b.f), n = voices.length;
  voices.forEach((r, i) => { r.pan = SEATS[n - 1]?.[i] ?? -1 + 2 * i / (n - 1); showLevels(r); });
}

let wider: View & { band: string } | null = null; // the view before going near a receiver
/** Go near a receiver on the waterfall, or from there back to what was in view before. */
function goNear(r: Receiver): void {
  const band = theBand().id;
  if (isNear(r)) { const back = wider; wider = null; return back?.band === band ? glide(back.lo, back.w) : wholeBand(); }
  // From one receiver to the next, the way back stays the one to the wider view.
  if (!receivers.some(isNear) || wider?.band !== band) wider = { band, ...goal() };
  const { lo, w } = nearby(r);
  glide(lo, w);
}

/** Everything a window's controls can do. */
function actions(r: Receiver): Acts {
  const act: Acts = {
    pick: () => pick(r),
    done: () => { showWindow(r); save(); },
    remove: () => { const read = readIn(r); drop(r); toast(`Removed ${r.mode} at ${mhz(r.f)}`, () => add({ ...keep(r), linked: undefined, ...read() })); },
    roll: () => { if (small.matches || isDocked(r)) goWhole(r); else if (inTalk()) { unroll(r); showWindow(r); } else roll(r); },
    expand: () => act.roll(),
    whole: () => goWhole(r),
    grab: () => { if (isElsewhere(r)) return toast(ONLY_OURS); leaveWhole(); setGrab(true); },
    restore: () => { r.icon = false; place(r); root(r); showWindow(r); },
    more: () => {
      r.more = !r.more;
      r.shade = false;
      r.extra = r.more ? drawer(r) + (r.room ?? 0) : 0;
      stretch(r, r.more ? drawer(r) : -drawer(r));
      aboutToChoose(r);
      showWindow(r); save();
    },
    room: (px) => {
      const by = px - (r.room ?? 0);
      r.room = px;
      r.extra = r.more ? drawer(r) + px : 0;
      stretch(r, by);
    },
    addPlace: () => { leaveWhole(); openSettings('elsewhere'); },
    elsewhere: (play) => {
      const whyNot = () => taped(r.rid) != null ? 'Stop the recording first. Only what this station hears can be recorded.' : isLive() ? '' : 'Go back to live first. Other places can only be heard live.';
      if (play && whyNot()) return toast(whyNot());
      if (play && r.replaying) { endReplay(r); r.replaying = 0; }
      chooseWay(r, play, whyNot);
    },
    tab: (tab) => { r.tab = tab; aboutToChoose(r); showWindow(r); save(); },
    near: () => { leaveWhole(); goNear(r); },
    about: () => askAboutMode(r.mode),
    mute: () => { r.mute = !r.mute; changed(r); },
    solo: () => { r.solo = !r.solo; if (r.solo) r.mute = false; changed(r); },
    quiet: () => { r.quiet = !r.quiet; changed(r); },
    stereo: () => {
      if (onMobileData()) return toast('This stays in mono, to save your data.');
      r.stereo = !wantsStereo(r);
      changed(r);
    },
    whistle: () => { r.fx.whistle = !r.fx.whistle; changed(r); },
    captions: () => {
      r.nocc = !r.nocc;
      if (isElsewhere(r) && !r.nocc && !r.captioned) toast('Its captions begin when Elsewhere is off.');
      showWindow(r); retune(r); save();
    },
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
    log: () => { const at = playhead() - (r.replaying ? clamp(secondsBehind(r.rid), 0, REPLAY) * 1000 : 0); addLogEntry({ d: day(at), t: utcSeconds(at), f: mhz(r.f), m: r.mode, n: '' }); }, // which may be in the past
    bookmark: () => keepThis(r),
    tape: () => {
      if (taped(r.rid) != null) return stopTape(r.rid);
      if (isElsewhere(r)) return toast(ONLY_OURS);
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
    clear: () => empty(r),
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
    byDigit: (f) => {
      const { lo, hi, name } = theBand();
      if (!r.lock && (f < lo || f > hi)) return toast(`${mhz(f)} MHz is outside ${name}, which covers ${lo / 1000} to ${hi / 1000} MHz.`);
      tune(r, f, true);
    },
    slide: (f) => tune(r, snap(r.mode, f, 6)?.f ?? settle(r.mode, f, 8)),
    jump: (f, near) => tune(r, signals().find((s) => modeFor(s) === r.mode && Math.abs(s.f - f) < near)?.f ?? f),
    typed: (words) => {
      const b = theBand(), all = readings(words), here = all.find(({ f }) => f >= b.lo && f <= b.hi);
      if (here) goTo(here.f, here.mode, r);
      r.q<HTMLInputElement>('.fr').value = mhz(r.f);
      if (here) return;
      // On another band only Go to can take the radio there, after a click.
      if (!openGoTo(words, true)) toast(`${b.name} covers ${b.lo / 1000} to ${b.hi / 1000} MHz.`);
    },
    mode: (name) => {
      become(r, name);
      if (!r.lock) r.f = snap(name, r.f, 6)?.f ?? r.f;
      spread(); place(r); changed(r); act.clear(); begin(r);
    },
    resize: (s, dx, dy) => { grow(r, s, dx, dy); closeUp(r); },
  };
  return act;
}

/** Replay the last seconds, or go back to live if that is going on. */
export function hearAgain(r = selected): void {
  if (!r) return;
  if (!isOn()) return toast('Press Listen first.');
  showStatus(r); // a replay may have ended while nobody looked
  if (r.replaying) endReplay(r); else again(r, REPLAY);
  r.replaying = r.replaying ? 0 : performance.now();
  showStatus(r);
}

// ---------- opening by pointing ----------
/** What people normally use at a frequency, for when no signal is known there. */
function usualMode(f: Khz): ModeName {
  if (f > 30_000) return 'FM';
  return theBand().segments.filter((s) => s[0] <= f).at(-1)?.[1] === 'Morse' ? 'CW' : f < 10_000 ? 'LSB' : 'USB';
}
/** Where a click on empty band goes. */
export const landing = (f: Khz): Khz => settle(selected?.mode ?? usualMode(f), f);
/** Point at a signal and it opens in the right mode. On empty band, the selected receiver tunes there, or to `to`. */
export function openAt(f: Khz, to = f, y?: number): void {
  const s = under(f), mode = s && modeFor(s);
  if (mode) return openSignal(s, false, y);
  if (selected) tune(selected, to); else add({ mode: usualMode(f), f: to, clicked: y });
  save();
}
/** Open a signal. With `heard` it can be heard whatever it is. Otherwise text opens muted, except for
 *  Morse while no voice is on. `y` is where on the band somebody clicked for it. */
export function openSignal(s: Pick<Signal, 'f' | 'mode' | 'decoder'>, heard?: boolean, y?: number): void {
  metPage();
  const mode = modeFor(s);
  if (!mode) return;
  const old = receivers.find((r) => Math.abs(r.f - s.f) < .08), spare = isFull() && [selected, ...receivers].find(isFree);
  const sound: Sound = (heard || mode === 'CW' && !receivers.some((r) => r !== spare && !r.reads && !r.mute)) && { mute: false };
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
/** Mute all but one, with a way back. `undoMove` belongs to a receiver that was moved for it. */
function hearOnly(chosen: Receiver, undoMove: (() => void) | null): void {
  Object.assign(chosen, { mute: false, solo: false } satisfies Partial<typeof chosen>);
  const others = receivers.filter((r) => r !== chosen && (r.solo || !r.mute)), were = others.map((r): [Receiver, boolean, boolean] => [r, r.mute, r.solo]);
  for (const r of others) { Object.assign(r, { mute: true, solo: false } satisfies Partial<typeof r>); showWindow(r); }
  showWindow(chosen);
  mixAll();
  save();
  const muted = !others.length ? '' : others.length > 1 ? 'Your other receivers are muted' : 'Your other receiver is muted';
  if (muted || undoMove) toast([undoMove && `Moved receiver ${chosen.id}`, muted].filter(Boolean).join('. '), () => {
    undoMove?.();
    for (const [r, mute, solo] of were) if (receivers.includes(r)) { Object.assign(r, { mute, solo } satisfies Partial<typeof r>); showWindow(r); }
    mixAll();
    save();
  });
}
/** Open what a link leads to, exactly there and in that mode, as the only thing to be heard. */
export function openShared({ f, mode }: Pick<Heard, 'f' | 'mode'>): Receiver | null {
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
const isFree = (r: Receiver | null): r is Receiver => !!r && !r.lock && !r.pic && taped(r.rid) == null && !isLinked(r);
/** With all receivers in use, one of them goes to the signal instead. */
function moveTo(r: Receiver, mode: ModeName, f: Khz, sound: Sound): Receiver {
  toast(`Moved receiver ${r.id}`, take(r, mode, f, sound));
  return r;
}
/** Take it there, and return what brings it back. */
function take(r: Receiver, mode: ModeName, f: Khz, sound: Sound): () => void {
  const read = readIn(r), before = { ...keep(r), room: 0, reads: r.reads, digital: r.digital, extra: r.extra };
  Object.assign(r, { icon: false, mute: reads(mode) && !MODES[mode].heard, ...sound } satisfies Partial<typeof r>);
  turnTo(r, mode, f);
  pick(r);
  return () => {
    if (!receivers.includes(r)) return;
    endLine(r.list.at(-1));
    Object.assign(r, before, read(), { dock: r.dock, replaying: 0, unread: '', pic: null, talker: '' });
    hang(r);
    wipe(r);
    spread(); place(r); changed(r); addRow(r);
  };
}
/** Take the strongest free signal for a mode, from the Modes window. */
export function openMode(mode: ModeName, f?: Khz): void {
  const s = f == null ? signals().filter((q) => modeFor(q) === mode && !isOpenAt(q.f, .05)).sort((a, b) => b.snr - a.snr)[0] : snap(mode, f);
  if (!s && f != null) f = settle(mode, f);
  const known = usual(mode).find((q) => !isOpenAt(q, .05));
  const r = add({ mode, f: s?.f ?? f ?? known ?? view.lo + view.w / 2 });
  if (!r) return;
  if (!inView(r.f)) center(r.f);
  if (!s && f == null && !known) toast(`No free ${mode} signal on ${theBand().name}, so it's at the center of the view.`);
  save();
}
/** Take a receiver to a frequency on this band, in another mode if there is one to it, or open one there. */
export function goTo(f: Khz, mode?: ModeName, r = selected): void {
  if (mode && !available().includes(mode)) return toast(`${mode} can't be read on this station.`);
  if (!r) add({ mode: mode ?? usualMode(f), f }); else if (mode && !r.lock) turnTo(r, mode, f); else tune(r, f, true);
  if (!inView(f)) center(f);
  save();
}
/** Open a bookmark, or go to it if it is open already. */
export function openMark({ f, mode }: { f: Khz, mode: ModeName }): void {
  const old = receivers.find((r) => r.mode === mode && Math.abs(r.f - f) < .05);
  if (old) { old.icon = false; place(old); showWindow(old); pick(old); } else if (!add({ mode, f })) return;
  if (!inView(f)) center(f);
  save();
}

/** The mode that reads what a decoder does. One signal out of the many that a skimmer reads is heard best by itself. */
const modeOf = (decoder: string): ModeName | undefined => ONE_OF.get(decoder) ?? modeNames.find((m) => MODES[m].decoder === decoder);
/** Whether a receiver here can turn into text what that decoder reads. */
export const canRead = (decoder: string): boolean => { const mode = modeOf(decoder); return !!mode && available().includes(mode); };
/** Where a receiver has to be for something at `f`: right there, or where everybody in that mode is. */
const dialFor = (mode: ModeName, f: Khz): Khz => MODES[mode].mode === 'cw' ? f : usual(mode).find((d) => covers({ mode, f: d, bw: MODES[mode].bw }, f)) ?? f;

/** For a row in Conversations: open a signal, or what a decoder read, and take `r` there if it is free to go.
 *  Gives the receiver, whether it is a new one, or null when none is to be had. */
export function openWith(r: Receiver | null | undefined, { mode: name, decoder, f }: { mode?: Signal['mode'], decoder: string | null, f: Khz }): { r: Receiver, fresh: boolean } | null {
  const byName = decoder ? modeOf(decoder) : modeFor({ mode: name ?? null }), known = byName && available().includes(byName);
  // What no window can read by itself can still be heard.
  const mode = known ? byName : 'USB', to = known ? decoder ? dialFor(mode, f) : f : f - 1;
  const old = receivers.find((q) => q.mode === mode && Math.abs(q.f - to) < (decoder ? .04 : .08)), sound: Sound = (!reads(mode) || mode === 'CW') && { mute: false };
  if (old) {
    old.icon = false;
    if (sound && old.mute) { old.mute = false; mixAll(); }
    place(old); showWindow(old); pick(old); save();
    return { r: old, fresh: false };
  }
  if (r && receivers.includes(r) && isFree(r)) {
    const same = r.mode === mode;
    take(r, mode, to, sound);
    // Of the one before, nothing stays.
    if (same) { r.pic = null; wipe(r); begin(r); }
  } else {
    r = isFull() ? [selected, ...receivers].find(isFree) : null;
    if (r) moveTo(r, mode, to, sound); else r = add({ mode, f: to, ...sound });
    if (!r) return null;
    save();
    return { r, fresh: true };
  }
  save();
  return { r, fresh: false };
}

/** From the log: go to where something was decoded, in a receiver that is on it already or in a new one. */
export function openHeard({ decoder, f }: Pick<Entry, 'decoder' | 'f'>): void {
  const mode = modeOf(decoder);
  const old = receivers.find((r) => (mode ? r.mode === mode : r.digital) && covers(r, f));
  if (old) { old.icon = old.shade = false; place(old); showWindow(old); pick(old); } else if (mode) {
    if (!add({ mode, f: dialFor(mode, f) })) return;
  }
  if (!inView(f)) center(f);
  save();
}

/** People talking now that no receiver of ours is on, going up the band. */
const talkers = (all: Choice[] = best(isVoice)): Choice[] => all.filter((s) => !receivers.some((q) => Math.abs(q.f - s.f) < (isVoice(q.mode) ? .6 : .1))).sort((a, b) => a.f - b.f);
let visited: Khz[] = []; // where Find a voice and Scan have been on this round
/** The next one up the band and around: first everybody who is clear, then the weak ones, then from the start. */
function nextTalker(from: Khz, among: Choice[] | undefined): Choice | undefined {
  const all = talkers(among);
  if (from && !visited.includes(from)) visited.push(from);
  const up = (list: Choice[]) => list.find((s) => s.f > from) ?? list[0], fresh = all.filter((s) => !visited.some((f) => Math.abs(f - s.f) < .6));
  if (fresh.length) return up(fresh.filter(isClear)) ?? up(fresh);
  visited = from ? [from] : [];
  return up(all.filter(isClear)) ?? up(all);
}
/** Jump to the next person talking, going up the band and around. Scanning does the same without a word. */
export function findVoice(quietly?: boolean): void {
  const r = selected && !selected.reads && !selected.lock ? selected : receivers.find((q) => !q.reads && !q.lock);
  const s = nextTalker(r?.f ?? 0, quietly ? scan?.among?.() : undefined);
  const mode = s && (s.as ?? modeFor(s));
  if (!mode) { if (!quietly) toast(`Nobody${receivers.length ? ' else' : ''} is talking on ${theBand().name} right now.`); return; }
  if (!r) { add({ mode, f: s.f }); return save(); }
  if (r.mode !== mode) { r.mode = mode; r.bw = MODES[mode].bw; }
  pick(r, quietly);
  tune(r, s.f, true);
  if (!inView(s.f)) center(s.f);
}

// ---------- scanning ----------
const LONGEST = 45_000, PATIENCE = 8000; // how long to stay, and to wait where nothing clear is heard
const HEARD_DB = 7; // on recordings the peaks of clear voices are above this every few seconds, and hum never is
let scan: Scan | null = null; // { f, since, heardAt, triedAt, among }
export const isScanning = (): boolean => !!scan;
export const scansSome = (): boolean => !!scan?.among;
/** Go from one conversation to the next: a while with each, and less where nobody can be made out.
 *  `among` gives the signals to choose from, if not every voice will do, each with the mode to hear it `as`. */
export function setScan(on: boolean, among?: () => Choice[]): void {
  scan = on ? { f: null, since: 0, heardAt: 0, triedAt: 0, among } : null;
  visited = [];
  $('scan').setAttribute('aria-pressed', on);
  if (on) tickScan();
}
export function tickScan(now: ClockMs = performance.now()): void {
  if (!scan) return;
  const r = selected;
  if (scan.f != null && (!r || Math.abs(r.f - scan.f) > .3)) return stopScan(); // tuned by hand: that is what they want to hear
  if (r?.heard?.active && r.heard.snr >= HEARD_DB && now - r.heard.since < 1500) scan.heardAt = now;
  if (scan.f != null && (now - scan.since < LONGEST && now - scan.heardAt < PATIENCE || now - scan.triedAt < 1000)) return;
  scan.triedAt = now;
  findVoice(true);
  if (selected && selected.f !== scan.f) scan = { ...scan, f: selected.f, since: now, heardAt: now, triedAt: now };
}
function stopScan(): void { setScan(false); toast('Stopped scanning, because you tuned somewhere yourself.'); }

// ---------- the layout of each band ----------
function empty(r: Receiver): void { r.openedAt = 0; r.list = []; r.old = null; r.pic = null; wipe(r); showStatus(r); }
/** The windows stay, and what was read in them goes. */
export function emptyReceivers(): void { emptied++; for (const r of receivers) { forgetReader(r); empty(r); } }
let emptied = 0;
/** What was read in a window, for Undo, which must not bring back what had to go meanwhile. */
function readIn({ list, old }: Receiver): () => Pick<Receiver, 'list' | 'old'> { const when = emptied; return () => when === emptied ? { list, old } : { list: [], old: null }; }
export function clearReceivers(): void {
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
export function restoreLayout(): boolean {
  const { id, lo, hi } = theBand(), kept = store.layouts[id];
  ready = true;
  if (!kept) return false;
  byItself(() => { for (const { f, mode, ...rest } of kept.slice(0, station.maxReceivers).map(readKept)) if (mode && f != null && f >= lo && f <= hi) add({ ...rest, f, mode }); });
  return true;
}
export const rememberLayout = (): void => { if (station.band && ready) store.layouts[station.band.id] = receivers.map(keep); };
/** On a first visit, open what the owner chose, or the best text signal and the best to listen to, one of them to be heard.
 *  Returns false when there is nothing yet. */
export function openFirst(): boolean {
  const { opens } = theBand();
  if (opens) return !!byItself(() => add({ f: opens.f, mode: modeFor(opens) }));
  const text = best((m) => reads(m) && m !== 'CW')[0] ?? chart(), morse = best((m) => m === 'CW');
  const sound = best(isVoice)[0] ?? best((m) => m === 'AM' || m === 'WFM')[0] ?? morse.find((s) => !isAtEdge(s.f)) ?? morse[0];
  byItself(() => { for (const s of [text, sound]) if (s && !isOpenAt(s.f)) add({ mode: modeFor(s), f: s.f, ...s === (sound ?? text) && { mute: false } }); });
  return !!(text || sound);
}
export const tidyWindows = (): void => { tidy((r) => Object.assign(r, plainSize(r), { room: 0 })); for (const r of receivers) { showOthers(r); closeUp(r); } };

export function drawTags(): void { for (const r of receivers) showTag(r, false); layTags(); }
export function redrawWindows(): void { for (const r of receivers) { place(r); showWindow(r); } }
export function tickCloseUps(now: ClockMs): void { for (const r of receivers) closeUp(r, now); tickLooks(now); tickWhole(now); }
// What was decoded before we came may arrive after a window has opened.
export function tickStatus(): void {
  for (const r of receivers) {
    recall(r);
    if (isOffered(r) !== r.offered) showWindow(r);
    showStatus(r);
  }
}
