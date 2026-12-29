// A link to what somebody hears, even to a moment of it: the words after # in the address, as in
// #3860-lsb or #3860-lsb@2026-12-25T06:41:07Z. They come from strangers, so nothing but that exact
// pattern is read, and only words made here from what was understood are ever shown.
import { clockTime, isLive, keeps, keptFor, lastRow, live, playhead } from './clock.js';
import { MODES, available } from './modes.js';
import { isSilent } from './silent.js';
import { station } from './state.js';
import { coarse, el, toast } from './util.js';

const PATTERN = /^#(\d{1,8}(?:\.\d{1,2})?)-([a-z\d-]{2,20})(?:@(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ))?$/, LONGEST = 60;
const DAY = 86_400_000, AHEAD = 1000; // milliseconds. Clocks differ a little
const LEAST = 5;                      // seconds that a moment must still be kept to be worth sending
const PATIENCE = 1000, LINGER = 10_000; // milliseconds: between two changes of the address, and that it stays at one moment
const demo = new URLSearchParams(location.search).has('demo');

const wordOf = (mode) => mode.toLowerCase().replace(/[^a-z\d-]/g, '');
const byWord = new Map(Object.keys(MODES).map((mode) => [wordOf(mode), mode]));
/** Megahertz as people say them: 3.860, 7.0742. */
export const spoken = (khz) => (khz / 1000).toFixed(5).replace(/0{1,2}$/, '');

/** The words for a frequency in kilohertz, a mode and perhaps a moment. */
export const wordsFor = ({ f, mode }, ms) => `#${+f.toFixed(2)}-${wordOf(mode)}${ms == null ? '' : `@${new Date(ms).toISOString().slice(0, 19)}Z`}`;
/** What such words mean, or null for anything else. */
export function readWords(words) {
  const [, khz, word, time] = words.length <= LONGEST && PATTERN.exec(words) || [];
  const f = Number(khz), mode = byWord.get(word), ms = time ? Date.parse(time) : null;
  if (!(f > 0) || !mode || Number.isNaN(ms)) return null;
  // Some browsers take the 31st of February for a day in March.
  return time && new Date(ms).toISOString().slice(0, 19) !== time.slice(0, 19) ? null : { f, mode, ms };
}

// ---------- the link this page was opened with ----------
let link = null;
/** Take a link out of the address, unless this page wrote it there itself. */
export function takeLink(words = location.hash) {
  if (demo || words === history.state?.heard) return;
  link = readWords(words) ?? link;
}
export function dropLink() { link = null; }
/** An address that only says what is open here anyway, as in a bookmark of one's own, is no gift. */
export function dropOwn(open) { if (link && link.ms == null && open.some((r) => r.mode === link.mode && Math.abs(r.f - link.f) < .02)) link = null; }

const covers = (b, f) => f >= b.lo && f <= b.hi;
/** What the link can lead to right now: `hear`, `over` for a moment that is gone, `away` while another
 *  band is on, `none` for what this station doesn't offer. Null without a link that makes sense. */
export function offered() {
  if (!link || !station.band || isSilent()) return null;
  const { f, mode, ms } = link, now = live();
  if (ms != null && (ms > now + AHEAD || ms < now - DAY)) return null;
  const { bands } = station, band = covers(station.band, f) ? station.band : bands.find((b) => b.on && covers(b, f)) ?? bands.find((b) => covers(b, f));
  const fits = band && available().includes(mode) && !(MODES[mode].wide > band.hi - band.lo);
  return { ...link, band, kind: !fits ? 'none' : band !== station.band ? 'away' : ms == null || keeps(ms) ? 'hear' : 'over' };
}

// ---------- the address ----------
let wroteAt = -PATIENCE, moment = 0;
/** Called often: the address says what the selected receiver is on, so that it can be copied from there, too. */
export function writeAddress(r) {
  const now = performance.now();
  if (demo || now - wroteAt < PATIENCE) return;
  if (link) {
    // The page has no better idea of the time than this computer's clock until the first row came.
    if (offered() || lastRow() == null) return;
    link = null;
  }
  if (!isLive() && Math.abs(playhead() - moment) > LINGER) moment = playhead();
  const words = r ? wordsFor(r, isLive() ? null : moment) : '';
  if (location.hash === words && (history.state?.heard ?? '') === words) return;
  wroteAt = now;
  try { history.replaceState({ heard: words }, '', location.pathname + location.search + words); } catch { /* some browsers count, and refuse for a while */ }
}

// ---------- giving it to somebody ----------
/** Phones have a sheet for this. On a computer it only gets in the way of pasting. */
const hasSheet = () => coarse.matches && !!navigator.share;
export const canShare = () => !demo;
export const shareName = () => hasSheet() ? 'Share link' : 'Copy link';

function howLong(seconds) {
  const minutes = Math.round(seconds / 60);
  return seconds < 50 ? 'for less than a minute more' : minutes === 1 ? 'for about the next minute' : `for about the next ${minutes} minutes`;
}
/** Hand over a link to a frequency and mode, and to the moment `ms` if there is one. */
export async function share(what, ms = null) {
  const left = ms == null ? 0 : keptFor(ms), kept = left > LEAST;
  const url = location.origin + location.pathname + wordsFor(what, kept ? ms : null);
  const words = kept ? `Whoever opens it hears ${spoken(what.f)} from ${clockTime(ms)}${left < Infinity ? `, ${howLong(left)}` : ''}.` : `It opens on ${spoken(what.f)}.${ms == null ? '' : ' That moment is no longer kept.'}`;
  if (hasSheet()) {
    try { await navigator.share({ url }); return toast(words); } catch (e) { if (e.name === 'AbortError') return; }
  }
  toast(await copy(url) ? `Copied. ${words}` : 'This browser did not allow copying.');
}
export async function copy(words) {
  try { await navigator.clipboard.writeText(words); return true; } catch { /* only secure pages may, so do it the old way */ }
  const field = el('textarea'), before = document.activeElement;
  field.value = words;
  field.style.cssText = 'position:fixed;opacity:0';
  document.body.append(field);
  field.select();
  const done = document.execCommand('copy');
  field.remove();
  before?.focus({ preventScroll: true });
  return done;
}
