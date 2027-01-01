// A link to what somebody hears, even to a moment of it: the words after # in the address, as in
// #3860-lsb or #3860-lsb@2026-12-25T06:41:07Z. They come from strangers, so nothing but that exact
// pattern is read, and only words made here from what was understood are ever shown.
import { clockTime, isLive, keeps, keptFor, lastRow, live, playhead } from './clock.js';
import { MODES, available, modeNames } from './modes.js';
import { isSilent } from './silent.js';
import { station } from './state.js';
import { coarse, el, isThing, toast } from './util.js';
import type { ModeName } from './modes.js';
import type { Band } from './state.js';

/** What a link leads to, and the moment of it, if it is about one. */
export type Heard = Tuned & { ms: SignalMs | null };
type Tuned = { f: Khz, mode: ModeName };
/** The same with what can become of it now, and the band it is on. For `none` there may be no such band. */
export type Offer = Heard & ({ band: Band, kind: 'hear' | 'over' | 'away' } | { band: Band | undefined, kind: 'none' });

const PATTERN = /^#(\d{1,8}(?:\.\d{1,2})?)-([a-z\d-]{2,20})(?:@(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ))?$/, LONGEST = 60;
const DAY = 86_400_000, AHEAD = 1000; // milliseconds. Clocks differ a little
const LEAST = 5;                      // seconds that a moment must still be kept to be worth sending
const PATIENCE = 1000, LINGER = 10_000; // milliseconds: between two changes of the address, and that it stays at one moment
const demo = new URLSearchParams(location.search).has('demo');

const wordOf = (mode: ModeName): string => mode.toLowerCase().replace(/[^a-z\d-]/g, '');
const byWord = new Map(modeNames.map((mode): [string, ModeName] => [wordOf(mode), mode]));
/** Megahertz as people say them: 3.860, 7.0742. */
export const spoken = (khz: Khz): string => (khz / 1000).toFixed(5).replace(/0{1,2}$/, '');

/** The words for a frequency in kilohertz, a mode and perhaps a moment. */
export const wordsFor = ({ f, mode }: Tuned, ms?: SignalMs | null): string => `#${+f.toFixed(2)}-${wordOf(mode)}${ms == null ? '' : `@${new Date(ms).toISOString().slice(0, 19)}Z`}`;
/** What such words mean, or null for anything else. */
export function readWords(words: string): Heard | null {
  const [, khz, word, time] = words.length <= LONGEST && PATTERN.exec(words) || [];
  const f = Number(khz), mode = byWord.get(word ?? ''), ms = time ? Date.parse(time) : null;
  if (!(f > 0) || !mode || Number.isNaN(ms)) return null;
  // Some browsers take the 31st of February for a day in March.
  return time && ms != null && new Date(ms).toISOString().slice(0, 19) !== time.slice(0, 19) ? null : { f, mode, ms };
}

// ---------- the link this page was opened with ----------
let link: Heard | null = null;
/** What this page wrote into the address last, if it did. */
const written = (): unknown => { const kept: unknown = history.state; return isThing(kept) ? kept.heard : undefined; };
/** Take a link out of the address, unless this page wrote it there itself. */
export function takeLink(words = location.hash): void {
  if (demo || words === written()) return;
  link = readWords(words) ?? link;
}
export function dropLink(): void { link = null; }
/** An address that only says what is open here anyway, as in a bookmark of one's own, is no gift. */
export function dropOwn(open: Tuned[]): void { const it = link; if (it && it.ms == null && open.some((r) => r.mode === it.mode && Math.abs(r.f - it.f) < .02)) link = null; }

const covers = (b: Band, f: Khz): boolean => f >= b.lo && f <= b.hi;
/** What the link can lead to right now: `hear`, `over` for a moment that is gone, `away` while another
 *  band is on, `none` for what this station doesn't offer. Null without a link that makes sense. */
export function offered(): Offer | null {
  if (!link || !station.band || isSilent()) return null;
  const { f, mode, ms } = link, now = live();
  if (ms != null && (ms > now + AHEAD || ms < now - DAY)) return null;
  const { bands } = station, band = covers(station.band, f) ? station.band : bands.find((b) => b.on && covers(b, f)) ?? bands.find((b) => covers(b, f));
  const fits = band && available().includes(mode) && !((MODES[mode].wide ?? 0) > band.hi - band.lo);
  if (!fits) return { ...link, band, kind: 'none' };
  return { ...link, band, kind: band !== station.band ? 'away' : ms == null || keeps(ms) ? 'hear' : 'over' };
}

// ---------- the address ----------
let wroteAt: ClockMs = -PATIENCE, moment: SignalMs = 0;
/** Called often: the address says what the selected receiver is on, so that it can be copied from there, too. */
export function writeAddress(r: Tuned | null | undefined): void {
  const now = performance.now();
  if (demo || now - wroteAt < PATIENCE) return;
  if (link) {
    // The page has no better idea of the time than this computer's clock until the first row came.
    if (offered() || lastRow() == null) return;
    link = null;
  }
  if (!isLive() && Math.abs(playhead() - moment) > LINGER) moment = playhead();
  const words = r ? wordsFor(r, isLive() ? null : moment) : '';
  if (location.hash === words && (written() ?? '') === words) return;
  wroteAt = now;
  try { history.replaceState({ heard: words }, '', location.pathname + location.search + words); } catch { /* some browsers count, and refuse for a while */ }
}

// ---------- giving it to somebody ----------
/** Phones have a sheet for this. On a computer it only gets in the way of pasting. */
const hasSheet = (): boolean => coarse.matches && !!navigator.share;
export const canShare = (): boolean => !demo;
export const shareName = (): string => hasSheet() ? 'Share link' : 'Copy link';

function howLong(seconds: number): string {
  const minutes = Math.round(seconds / 60);
  return seconds < 50 ? 'for less than a minute more' : minutes === 1 ? 'for about the next minute' : `for about the next ${minutes} minutes`;
}
/** Hand over a link to a frequency and mode, and to the moment `ms` if there is one. */
export async function share(what: Tuned, ms: SignalMs | null = null): Promise<void> {
  const left = ms == null ? 0 : keptFor(ms), kept = ms != null && left > LEAST;
  const url = location.origin + location.pathname + wordsFor(what, kept ? ms : null);
  const words = kept ? `Whoever opens it hears ${spoken(what.f)} from ${clockTime(ms)}${left < Infinity ? `, ${howLong(left)}` : ''}.` : `It opens on ${spoken(what.f)}.${ms == null ? '' : ' That moment is no longer kept.'}`;
  if (hasSheet()) {
    try { await navigator.share({ url }); return toast(words); } catch (e) { if (e instanceof Error && e.name === 'AbortError') return; }
  }
  toast(await copy(url) ? `Copied. ${words}` : 'This browser did not allow copying.');
}
export async function copy(words: string): Promise<boolean> {
  try { await navigator.clipboard.writeText(words); return true; } catch { /* only secure pages may, so do it the old way */ }
  const field = el('textarea'), before = document.activeElement;
  field.value = words;
  field.style.cssText = 'position:fixed;opacity:0';
  document.body.append(field);
  field.select();
  const done = document.execCommand('copy');
  field.remove();
  if (before instanceof HTMLElement || before instanceof SVGElement) before.focus({ preventScroll: true });
  return done;
}
