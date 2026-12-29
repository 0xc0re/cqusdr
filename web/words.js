// Decoded text: into its window, and drifting down the waterfall beside its signal.
import { on } from './connection.js';
import { live, playhead, span, timeOf } from './clock.js';
import { hear } from './heard.js';
import { listenerOf } from './link.js';
import { store } from './state.js';
import { at, land, TOP, width } from './view.js';
import { $, FONT, clamp } from './util.js';

const PER_PIXEL = 50; // milliseconds, the speed of the waterfall
const KEEP = 4000;
const SPELT = 500; // words that are being received at the same time
const MOST = 3, NEAR = 60; // messages that stand at one place, which is so many pixels wide: more would hide the signals
let falling = [];                // { ms, f, text, whole, said }, oldest first
const spelling = new Map();      // word being received, per signal
const heardHere = new Set();
let onPlace = () => {};
const newsTo = [], warnTo = [], readTo = [], wordsTo = [];
/** `fn` is told when the station has kept a finished picture. */
export function onNews(fn) { newsTo.push(fn); }
/** `fn` is told the words of a real warning. */
export function onWarning(fn) { warnTo.push(fn); }
/** `fn` is told each message and each word that was just read or said, with its frequency. */
export function onRead(fn) { readTo.push(fn); }
/** `fn` is told about every decoded item of a receiver. */
export function onWords(fn) { wordsTo.push(fn); }
/** `fn` is told about every decoded item that carries a position: its frequency, name, words, decoder, time and place. */
export function onPosition(fn) { onPlace = fn; }
/** What people said goes from the waterfall, and what was decoded stays. */
export function forgetSpeech() { falling = falling.filter((w) => !w.said); }
export function forgetWords() { falling = []; spelling.clear(); heardHere.clear(); }

on('earlier', ({ items }) => { for (const item of items) take(null, item, true); });
on('decoded', ({ id, item }) => take(id, item, false));
function take(id, item, earlier) {
  const at_ms = timeOf(item.at);
  if (at_ms == null) return;
  const entry = hear(item, at_ms);
  listenerOf(id)?.onDecoded?.({ ...item, at_ms }, entry);
  if (id != null) for (const tell of wordsTo) tell(id, item);
  // After going back, the same words are decoded again; they are already on the waterfall.
  const key = `${item.decoder} ${Math.round(item.freq_hz / 20)} ${Math.round(at_ms / 200)} ${item.payload.text ?? ''}`;
  if (heardHere.has(key)) return;
  heardHere.add(key);
  if (heardHere.size > KEEP * 2) heardHere.clear();
  const { payload: p } = item, f = item.freq_hz / 1000;
  isPast = earlier;
  if (item.decoder === 'alerts' && !earlier && p.type === 'message') warn(p.text);
  if (item.decoder === 'gallery' && !earlier) for (const tell of newsTo) tell(item);
  if (p.type === 'message') {
    drop(at_ms, f, p.text, true);
    if (p.position) onPlace({ f, name: p.from ?? p.text, text: p.text, decoder: item.decoder, at_ms, position: p.position, earlier });
  } else if (p.type === 'words') { if (p.words.length && !p.draft) drop(at_ms, f, p.words.map((w) => w.text).join(' '), false, true); } else if (p.type === 'stream') spell(`${item.decoder} ${Math.round(f * 50)}`, at_ms, f, p.text);
}

/** A real warning stays on the screen until someone has read it; a test only falls down the waterfall. */
function warn(words) {
  if (/not an alert/.test(words)) return;
  const box = $('alert');
  box.querySelector('span').textContent = words;
  box.querySelector('button').onclick = () => { box.hidden = true; };
  box.hidden = false;
  for (const tell of warnTo) tell(words);
}
let isPast = false; // what is told now was sent before we came
function drop(ms, f, words, whole = false, said = false) {
  if (!isPast) for (const tell of readTo) tell(words, f);
  const i = falling.findLastIndex((w) => w.ms <= ms);
  falling.splice(i + 1, 0, { ms, f, text: words.slice(0, 60), whole, said });
  if (falling.length > KEEP) falling.shift();
}
/** Streams arrive a few letters at a time; a word falls once it is complete. */
function spell(key, ms, f, letters) {
  let word = spelling.get(key);
  if (!word || ms - word.last > 5000 || ms < word.last) word = { ms, text: '' };
  for (const c of letters) {
    if (/\s/.test(c)) { if (word.text) drop(word.ms, f, word.text); word = { ms, text: '' }; } else { if (!word.text) word.ms = ms; word.text += c; }
  }
  word.last = ms;
  spelling.delete(key); // the latest is last
  spelling.set(key, word);
  if (spelling.size > SPELT) spelling.delete(spelling.keys().next().value);
}
/** What fell so long ago can't be gone back to any more. */
export function tidyWords() {
  const oldest = live() - span() * 1000;
  falling = falling.filter((w) => w.ms >= oldest);
}

/** On the flat waterfall. On the land relief.js has them written. */
export function drawWords() {
  if (land.on) return;
  const canvas = $('over'), W = width(), H = Math.max(10, $('scope').clientHeight - TOP), dense = Math.min(2, devicePixelRatio || 1);
  const across = Math.round(W * dense), down = Math.round(H * dense), c = canvas.getContext('2d');
  if (canvas.width !== across || canvas.height !== down) { canvas.width = across; canvas.height = down; }
  c.setTransform(dense, 0, 0, dense, 0, 0);
  c.clearRect(0, 0, W, H);
  if (!store.words) return;
  const first = TOP < 54 ? 30 : 8; // under the marks, where those stand on the waterfall
  writeWords(c, W, (f, ms) => { const y = ms / PER_PIXEL + 8; return y > H ? null : [at(f) / 100 * W, y, 1, y < first]; });
}
/** `spot` tells where something heard at a frequency so many milliseconds ago is written, how large, and whether not at
 *  all there. Null is beyond the end.
 *  `used` has places that are taken: from where, how far down and how wide. */
export function writeWords(c, W, spot, used = []) {
  const standing = new Map();
  c.textBaseline = 'middle';
  c.lineWidth = 5;
  c.lineJoin = 'round';
  c.strokeStyle = 'rgba(6,12,20,.9)';
  c.fillStyle = '#f3ecd6';
  const say = (words, x, y, size) => {
    const w = c.measureText(words).width;
    if (x + w + 12 > W) x -= w + 22;
    if (used.some((u) => x < u[0] + u[2] + 14 && x + w + 14 > u[0] && Math.abs(y - u[1]) < 21)) return false;
    used.push([x, y, w]);
    c.globalAlpha = size < 1 ? clamp(size * 2 - .8, .2, 1) : clamp(1.15 - y / 360, .35, 1);
    c.strokeText(words, x + 9, y);
    c.fillText(words, x + 9, y);
    return true;
  };
  c.font = '500 14px ' + FONT;
  const now = playhead();
  for (let i = falling.length - 1; i >= 0; i--) {
    const { ms, f, text, whole } = falling[i];
    if (ms > now) continue;
    const place = spot(f, now - ms);
    if (!place) break;
    const [x, y, size, not] = place;
    if (not || x < 0 || x > W) continue;
    if (size < 1) c.font = `500 ${Math.max(11, Math.round(14 * size))}px ${FONT}`;
    if (!whole) { say(text, x, y, size); continue; }
    const at = Math.round(x / NEAR), n = standing.get(at) ?? 0;
    if (n < MOST && say(text, x, y, size)) standing.set(at, n + 1);
  }
  c.globalAlpha = 1;
}
