// Captions in a strip of their own below the waterfall: who speaks, when, and what they say.
// It is there whenever a voice receiver is open, and the last few hundred turns can be read again.
import { live, seek, timeOf } from './clock.js';
import { listenerOf, onRefused } from './link.js';
import { MODES } from './modes.js';
import { openMark } from './receivers.js';
import { redraw } from './settings-kit.js';
import { openSignIn } from './sign-in.js';
import { under } from './signals.js';
import { save, station, store } from './state.js';
import { onWords } from './words.js';
import { placeAll } from './windows.js';
import { $, clamp, drag, el, mhz, text, toast, utc } from './util.js';

const KEEP = 400, LONG_AGO = 24 * 3600_000; // turns, and milliseconds
const SAME_TURN = 12_000; // milliseconds of silence after which someone starts anew
const LONG_TURN = 420;    // letters
const GONE = 12_000;      // a draft that nothing followed
const strip = $('capt'), list = strip.querySelector('.turns'), latest = $('capnew');
let turns = [];           // { r, id, color, f, mode, band, name, ms, last, words: [{ text, sure }], draft, draftAt } or { note }
let following = true;

const speaker = (r) => r.digital && r.talker ? r.talker : under(r.f)?.name ?? `${mhz(r.f)} ${r.mode}`;

/** Told by words.js about everything a receiver of ours decoded. */
onWords((id, item) => {
  const r = listenerOf(id), p = item.payload;
  if (!r?.el || p.type !== 'words') return;
  const words = p.words.filter((w) => w.text.trim()), ms = timeOf(item.at) ?? live();
  let turn = turns.findLast((t) => t.r === r && !t.note);
  if (!words.length) { if (turn) { turn.draft = null; paint(turn); } return; }
  const name = speaker(r), long = turn && !turn.draft && turn.words.reduce((n, w) => n + w.text.length + 1, 0) > LONG_TURN;
  // Going back in time or tuning elsewhere starts anew, too.
  if (!turn || long || Math.abs(turn.f - r.f) > .05 || turn.name !== name && r.digital || ms < turn.last - 3000 || ms - turn.last > SAME_TURN) {
    if (turn?.draft && !turn.words.length) forget(turn); else if (turn) { turn.draft = null; paint(turn); }
    turn = { r, id: r.id, color: r.color, f: r.f, mode: r.mode, band: station.band.id, name, ms, last: ms, words: [], draft: null };
    add(turn);
  }
  // The station's name may be known only after its first words.
  if (!r.digital && under(r.f)?.name && turn.name !== name) turn.el.querySelector('.hd b').textContent = turn.name = name;
  turn.last = Math.max(turn.last, ms);
  if (p.draft) Object.assign(turn, { draft: words, draftAt: performance.now() }); else { turn.words.push(...words); turn.draft = null; }
  paint(turn);
  scroll();
});
onRefused((why, r) => {
  if (!r?.el) return;
  for (const old of turns.filter((t) => t.note && (t.r === r || !t.r?.el.isConnected))) forget(old);
  add({ r, id: r.id, color: r.color, note: why, last: live() });
  scroll();
});

function add(turn) {
  turn.el = el('div', turn.note ? 'turn note' : 'turn');
  const badge = text('b', turn.id, 'who');
  badge.style.setProperty('--c', turn.color);
  if (turn.note) {
    turn.el.append(badge, text('p', turn.note));
    if (station.role !== 'owner') { const b = text('button', 'Sign in'); b.onclick = openSignIn; turn.el.append(b); }
  } else {
    const head = el('div', 'hd'), when = text('button', utc(turn.ms));
    when.title = 'Go back and hear this';
    when.onclick = () => replay(turn);
    head.append(text('b', turn.name), when);
    turn.el.append(badge, head, el('p'));
  }
  turns.push(turn);
  list.append(turn.el);
  if (turns.length > KEEP) forget(turns[0]);
  strip.classList.add('some');
  showCC();
}
function forget(turn) { turn.el.remove(); turns = turns.filter((t) => t !== turn); }
/** What was said a day ago goes, and what was said here doesn't keep a window that is gone. */
export function tidyCaptions() {
  const oldest = live() - LONG_AGO;
  for (const t of turns) { if (t.last < oldest) forget(t); else if (t.r && !t.r.el.isConnected) t.r = null; }
  if (!turns.length) { strip.classList.remove('some'); showCC(); }
}
function paint(turn) {
  const spoken = (w) => { if (w.sure > .45) return [w.text.trim(), ' ']; const e = text('u', w.text.trim()); e.title = 'Not sure about this word'; return [e, ' ']; };
  const p = turn.el.querySelector('p');
  p.replaceChildren(...turn.words.flatMap(spoken));
  if (turn.draft) p.append(text('i', turn.draft.map((w) => w.text.trim()).join(' ')));
}
function scroll() { if (following) list.scrollTop = list.scrollHeight; latest.hidden = following; }
list.addEventListener('scroll', () => { following = list.scrollHeight - list.scrollTop - list.clientHeight < 30; latest.hidden = following; });
latest.onclick = () => { following = true; scroll(); };

function replay(turn) {
  if (turn.band !== station.band.id) return toast('That was on another band. Only the band that is on now can be played again.');
  seek((live() - turn.ms) / 1000 + 1);
  if (MODES[turn.mode]) openMark({ f: turn.f, mode: turn.mode });
}
$('capcopy').onclick = async () => {
  const all = turns.filter((t) => t.words?.length).map((t) => `${utc(t.ms)} ${t.name}: ${t.words.map((w) => w.text.trim()).join(' ')}`).join('\n');
  if (!all) return toast('There is nothing to copy yet.');
  try { await navigator.clipboard.writeText(all); toast('Copied.'); } catch { toast('This browser did not allow copying.'); }
};
$('capx').onclick = toggleCC;

/** `voices` says whether a receiver is open that can have captions. */
export function showCC(voices = [...document.querySelectorAll('.pan.voice:not([data-nocc])')].length > 0) {
  const has = station.features.has('captions'), on = has && store.captions && voices;
  $('cc').hidden = !has;
  $('cc').setAttribute('aria-pressed', has && store.captions);
  if (strip.hidden !== on) return;
  strip.hidden = !on;
  if (on) tell(store.captionLines); else placeAll();
  scroll();
}
export function toggleCC() {
  store.captions = !store.captions;
  save();
  showCC();
  redraw();
  if (store.captions && strip.hidden) toast('Captions are on. They appear when a voice receiver is open.');
}
/** Drafts that nothing followed fade away. */
export function drawCaptions() {
  showCC();
  for (const t of turns.slice(-8)) {
    if (!t.draft || performance.now() - t.draftAt < GONE) continue;
    t.draft = null;
    if (t.words.length) paint(t); else forget(t);
  }
}

// ---------- one line, or all of it ----------
/** One line lies on the waterfall. Pressed, all that was said takes a strip of its own below it. */
function tell(all) {
  store.captionLines = !!all;
  strip.classList.toggle('line', !all);
  document.documentElement.classList.toggle('captioned', !!all);
  $('capline').hidden = !!all;
  $('capline').setAttribute('aria-expanded', !!all);
  if (all) size(store.captionRoom);
  following = true;
  scroll();
  placeAll(); // the windows keep clear of the line
}
/** The same, chosen in the settings. */
export function applyLines(all) { if (!strip.hidden) tell(all); }
$('capline').onclick = () => { tell(true); save(); if ($('capline').matches(':focus-visible')) $('capless').focus(); };
$('capless').onclick = () => { tell(false); save(); };

// ---------- its height ----------
const usual = () => innerHeight < 640 ? 84 : 148;
function size(px) {
  const tall = clamp(px > 0 ? px : usual(), 60, Math.max(60, innerHeight * .5));
  document.documentElement.style.setProperty('--cap', `${Math.round(tall)}px`);
  return tall;
}
const grip = $('capgrip'), shape = (px) => { store.captionRoom = size(px); scroll(); save(); };
drag(grip, () => ({ px: strip.clientHeight }), (s, dx, dy) => shape(s.px - dy), () => {});
grip.ondblclick = () => { store.captionRoom = -1; size(-1); save(); };
grip.onkeydown = (e) => { const d = { ArrowUp: 12, ArrowDown: -12 }[e.key]; if (d) { e.preventDefault(); shape(strip.clientHeight + d); } };
addEventListener('resize', () => { if (!strip.hidden) { size(store.captionRoom); scroll(); } });
