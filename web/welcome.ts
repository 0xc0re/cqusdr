// The front door: what a visitor sees first. One button starts the sound and opens what is on the band
// now. Above it stands what somebody shared with them, if they came by a link.
import { isOn, listen } from './audio.js';
import { ask as askBand } from './bands.js';
import { isLive, keeps, live, seek } from './clock.js';
import { onTold } from './link.js';
import { MODES, isVoice, reads } from './modes.js';
import { openShared } from './receivers.js';
import { connectDoor, drawAlone } from './help.js';
import { forgetHeld } from './hold.js';
import { offWayBack, onWayBack } from './way-back.js';
import { dropLink, offered, spoken } from './share.js';
import { best, listed } from './signals.js';
import { openSignIn } from './sign-in.js';
import { isSilent } from './silent.js';
import { station, theBand } from './state.js';
import { center, glide, inView } from './view.js';
import { $, ICON, el, say, small, tap, text, toast } from './util.js';
import type { ModeName } from './modes.js';
import type { Heard, Offer } from './share.js';
import type { Band } from './state.js';

/** What a link leads to, if that is something this station has. */
type Gift = Exclude<Offer, { kind: 'none' }>;
/** Writes the title of a large button and the line under it. */
type Write = (name: string, words: string) => void;

const SURE = 4; // lists of signals, one a second, before a band is called quiet
let shown = '', about = text('p', ''), busy = false, closed: () => void = () => {}, chosen: () => void = () => {};

/** `whenClosed` runs when a visitor goes in, and `whenChosen` when they take what was shared with them instead. */
export function openWelcome(whenClosed: () => void, whenChosen: () => void = () => {}): void { closed = whenClosed; chosen = whenChosen; $('hello').hidden = false; shown = ''; notAjar(); endReading(); drawWelcome(); }
export function closeWelcome(): void {
  if ($('hello').hidden) return;
  goIn();
  closed();
}
function goIn(): void { $('hello').hidden = true; notAjar(); endReading(); dropLink(); }

// ---------- while Help is read that was opened from the menu ----------
// The door steps aside then, or Help would lie behind it. It comes back with the end of Help, unless something was opened.
const root = document.documentElement;
export const isAjar = (): boolean => !$('hello').hidden && root.classList.contains('ajar');
function notAjar(): void { root.classList.remove('ajar'); forgetHeld('door'); }
connectDoor(() => {
  if ($('hello').hidden || isAjar()) return null;
  root.classList.add('ajar');
  return { of: 'door', back: notAjar, end: (opened) => {
    if ($('hello').hidden) return notAjar();
    if (opened !== 'receiver') return closeWelcome();
    // They chose what to hear, so nothing else is opened. Browsers allow sound only where somebody has just pressed.
    goIn();
    chosen();
    if (!isOn() && navigator.userActivation?.isActive !== false) listen(true);
  } };
});

// ---------- what somebody shared ----------
const NOT_HERE = 'That link leads to something this station doesn\'t offer now.';
const FOLLOWS = 30_000; // milliseconds that a change of band may take, the question to the others included
let going: Gift & { close: boolean, until: ClockMs } | null = null, wentAt: ClockMs = -Infinity; // a link whose band was asked for, and when we last went to a moment
let shownGift = '', tellGift: Write = () => {};

function since(ms: SignalMs): string {
  const minutes = Math.round((live() - ms) / 60_000), hours = Math.round(minutes / 60);
  return minutes < 1 ? 'less than a minute ago' : minutes === 1 ? 'a minute ago' : minutes < 90 ? `${minutes} minutes ago` : `${hours} hours ago`;
}
function kindOfSound(mode: ModeName): string {
  const { kind } = MODES[mode];
  return kind.startsWith('AM') ? 'A station' : kind === 'FM broadcast' ? 'An FM station' : kind.includes('voice') ? 'A voice' : kind.charAt(0).toUpperCase() + kind.slice(1);
}
/** What the button for it is called, and what stands under that. */
const GIFTS: { hear: (o: Heard) => [string, string], over: (o: Heard) => [string, string], away: (o: { band: Band }) => [string, string] } = {
  hear: ({ f, mode, ms }) => ['Hear what was shared with you', ms == null ? `Live on ${spoken(f)}.` : `${kindOfSound(mode)} on ${spoken(f)}, ${since(ms)}.`],
  over: ({ f }) => [`Hear ${spoken(f)} now`, 'That moment is no longer kept.'],
  away: ({ band }) => [`Go to ${band.name}`, `This was on ${band.name}. ${band.on ? `You are on ${theBand().name}.` : `${theBand().name} is on now.`}`],
};
const keyOf = (o: Offer | null): string => o ? [o.kind, o.f, o.mode, o.ms, o.band?.id, o.band?.on, theBand().id].join() : '';
/** Whether a link still waits for an answer, or for its band. */
export const linkWaits = (): boolean => !!offered() || !!going && performance.now() < going.until;

/** One click: the sound, the moment, and one receiver. `close`: seen from near. */
function follow(close = false): void {
  const o = offered();
  dropLink();
  if (!o || o.kind === 'none') return;
  if (o.kind !== 'away') return hear(o, close);
  going = { ...o, close, until: performance.now() + FOLLOWS };
  askBand(o.band);
}
function hear({ f, mode, ms, kind }: Gift, close: boolean): void {
  const kept = ms != null && keeps(ms), fresh = !inView(f);
  // Before the receiver opens, so that it starts at that moment.
  if (kept) { wentAt = performance.now(); seek((live() - ms) / 1000); } else if (!isLive()) seek(0);
  const r = openShared({ f, mode });
  if (!r) return;
  if (close) comeNear(f, MODES[mode].bw); else if (fresh) center(f);
  if (ms != null && !kept && kind !== 'over') toast(`That moment is no longer kept. This is ${spoken(f)} now.`);
}
/** The station said how far back it reaches. After a change of band, that is the last thing to know. */
export function linkArrives(): void {
  if (!going || station.band?.id !== going.band.id) return;
  const o = going;
  going = null;
  if (performance.now() < o.until) hear(o, o.close);
}
onTold((words) => {
  if (performance.now() - wentAt > 5000 || !/^Too many .* listening back/.test(words)) return false;
  toast('Too many people are listening back right now. Hear it live.');
  return true;
});

const card = el('div');
Object.assign(card, { id: 'shared', hidden: true });
card.setAttribute('role', 'dialog');
card.setAttribute('aria-label', 'Shared with you');
document.body.append(card);
function closeCard(): void {
  const inside = card.contains(document.activeElement);
  card.hidden = true;
  if (inside) $('scope').focus({ preventScroll: true });
}
card.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); dropLink(); closeCard(); } });
/** The same button on a small card, for whoever is inside already. */
function drawCard(gift: Offer | null): void {
  const key = keyOf(gift);
  if (gift?.kind === 'none') { dropLink(); gift = null; toast(NOT_HERE); }
  if (!gift) { if (!card.hidden) closeCard(); return; }
  if (!card.hidden && key === shownGift) return tellGift(...GIFTS[gift.kind](gift));
  shownGift = key;
  const [b, write] = bigButton(() => { closeCard(); follow(); }), not = text('button', '×', 'cl');
  tellGift = write;
  write(...GIFTS[gift.kind](gift));
  not.title = 'Not now';
  not.setAttribute('aria-label', 'Not now');
  not.onclick = () => { dropLink(); closeCard(); };
  card.replaceChildren(b, not);
  card.hidden = false;
  if ($('set').hidden) b.focus({ preventScroll: true });
}

/** Go so near to a signal that wide, in kilohertz, that it can be told apart. */
function comeNear(f: Khz, wide: Khz): void { const w = Math.max(40, wide * 4); glide(f - w / 2, w); }

/** A button with a title and a line under it, and what writes them. Every one turns the sound on. */
function bigButton(act: () => void): [HTMLButtonElement, Write] {
  const b = el('button', 'go', ICON.play), title = el('b'), why = el('span');
  b.append(title, why);
  b.onclick = () => { listen(true); act(); };
  return [b, (name, words) => { if (title.textContent !== name) title.textContent = name; if (why.textContent !== words) why.textContent = words; }];
}

/** The door stays as it is while people look at it: a button that moves is hard to click. */
export function drawWelcome(): void {
  const gift = offered(), giftKey = keyOf(gift);
  if ($('hello').hidden) { endReading(); return drawCard(gift); }
  if (reading) return;
  card.hidden = true;
  const silent = isSilent(), key = [silent, giftKey, station.band?.id].join('|');
  if (key !== shown) build(silent, gift);
  shown = key;
  shownGift = giftKey;
  if (gift && gift.kind !== 'none') tellGift(...GIFTS[gift.kind](gift));
  if (silent) return;
  if (best(() => true).length) busy = true;
  const words = !busy && listed() >= SURE ? 'This band is quiet right now. You hear the next one who starts.' : document.querySelector<HTMLMetaElement>('meta[name=description]')!.content; // index.html has it
  if (about.textContent !== words) about.textContent = words;
}
function build(silent: boolean, gift: Offer | null): void {
  const door = el('div'), go = (act: () => void, cls?: string): Write => {
    const [b, write] = bigButton(act);
    if (cls) b.classList.add(cls);
    door.append(b);
    return write;
  };
  busy = false;
  about = text('p', silent ? 'No radio is working here right now. The sound comes by itself when one does. If this is your station, sign in and set up a radio.' : '');
  door.append(text('h2', station.name), about);
  if (gift?.kind === 'none') door.append(text('p', NOT_HERE, 'lost')); else if (gift) {
    tellGift = go(() => { $('hello').hidden = true; chosen(); follow(true); }, 'gift');
  }
  if (silent) {
    const own = text('button', 'Sign in', 'own'), skip = text('button', 'Look around', 'skip');
    own.onclick = () => { closeWelcome(); openSignIn(); };
    skip.onclick = closeWelcome;
    door.append(own, skip);
  } else go(closeWelcome)('Start listening', `Hear what is on ${station.band?.name ?? 'the band'} now. ${tap('Then click anything bright to hear it.')}`);
  const link = text('button', 'What this station keeps about you', 'keeps');
  link.onclick = tellPrivacy;
  door.append(link);
  $('hello').replaceChildren(door);
  door.querySelector('button')!.focus({ preventScroll: true });
}

// ---------- what the station keeps ----------
let reading = false;
/** Show that topic in the door, as everything else is behind it. False if there is no door to show it in. */
export function tellPrivacy(): boolean {
  if ($('hello').hidden || isAjar()) return false;
  if (reading) return true;
  reading = true;
  if (small.matches) onWayBack('door', backToDoor);
  const door = el('div', 'reads'), back = el('button', 'back', '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M12 4l-6 6 6 6"/></svg>'), page = el('div', 'topics');
  back.append(text('span', 'Back'));
  back.onclick = backToDoor;
  door.append(back, page);
  $('hello').replaceChildren(door);
  const load = async (): Promise<void> => {
    page.replaceChildren(text('p', 'One moment…'));
    back.focus({ preventScroll: true, focusVisible: false });
    let parts: HTMLElement[];
    try { parts = await drawAlone('privacy.md'); } catch (e) {
      const again = text('button', 'Try again', 'again');
      again.onclick = load;
      const words = `Help could not be loaded: ${e instanceof Error ? e.message : String(e)}.`;
      parts = [text('p', words), again];
      say(words);
    }
    if (!page.isConnected) return;
    page.replaceChildren(...parts);
    page.querySelector<HTMLElement>('h3,button')?.focus({ preventScroll: true, focusVisible: false });
  };
  load();
  return true;
}
function endReading(): void { reading = false; offWayBack('door'); }
function backToDoor(): void {
  endReading();
  shown = '';
  drawWelcome();
  $('hello').querySelector<HTMLElement>('.keeps')?.focus({ preventScroll: true, focusVisible: false });
}
/** Back from it to the door, if it is shown. */
export function stopReading(): boolean { if (!reading) return false; backToDoor(); return true; }
