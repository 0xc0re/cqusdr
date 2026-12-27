// The front door: what a visitor sees first. One button starts the sound and opens what is on the band
// now. Above it stands what somebody shared with them, if they came by a link.
import { listen } from './audio.js';
import { ask as askBand } from './bands.js';
import { isLive, keeps, live, seek } from './clock.js';
import { onTold } from './link.js';
import { MODES, isVoice, reads } from './modes.js';
import { openShared } from './receivers.js';
import { dropLink, offered, spoken } from './share.js';
import { best, listed } from './signals.js';
import { openSignIn } from './sign-in.js';
import { isSilent } from './silent.js';
import { station } from './state.js';
import { center, glide, inView } from './view.js';
import { $, ICON, el, tap, text, toast } from './util.js';

const SURE = 4; // lists of signals, one a second, before a band is called quiet
let shown = '', about = null, busy = false, closed = () => {}, chosen = () => {};

/** `whenClosed` runs when a visitor goes in, and `whenChosen` when they take what was shared with them instead. */
export function openWelcome(whenClosed, whenChosen = () => {}) { closed = whenClosed; chosen = whenChosen; $('hello').hidden = false; shown = ''; drawWelcome(); }
export function closeWelcome() {
  if ($('hello').hidden) return;
  $('hello').hidden = true;
  dropLink();
  closed();
}

// ---------- what somebody shared ----------
const NOT_HERE = 'That link leads to something this station doesn\'t offer now.';
const FOLLOWS = 30_000; // milliseconds that a change of band may take, the question to the others included
let going = null, wentAt = -Infinity; // a link whose band was asked for, and when we last went to a moment
let shownGift = '', tellGift = () => {};

function since(ms) {
  const minutes = Math.round((live() - ms) / 60_000), hours = Math.round(minutes / 60);
  return minutes < 1 ? 'less than a minute ago' : minutes === 1 ? 'a minute ago' : minutes < 90 ? `${minutes} minutes ago` : `${hours} hours ago`;
}
function kindOfSound(mode) {
  const { kind } = MODES[mode];
  return kind.startsWith('AM') ? 'A station' : kind === 'FM broadcast' ? 'An FM station' : kind.includes('voice') ? 'A voice' : kind[0].toUpperCase() + kind.slice(1);
}
/** What the button for it is called, and what stands under that. */
const GIFTS = {
  hear: ({ f, mode, ms }) => ['Hear what was shared with you', ms == null ? `Live on ${spoken(f)}.` : `${kindOfSound(mode)} on ${spoken(f)}, ${since(ms)}.`],
  over: ({ f }) => [`Hear ${spoken(f)} now`, 'That moment is no longer kept.'],
  away: ({ band }) => [`Go to ${band.name}`, `This was on ${band.name}. ${band.on ? `You are on ${station.band.name}.` : `${station.band.name} is on now.`}`],
};
const keyOf = (o) => o ? [o.kind, o.f, o.mode, o.ms, o.band?.id, o.band?.on, station.band.id].join() : '';
/** Whether a link still waits for an answer, or for its band. */
export const linkWaits = () => !!offered() || !!going && performance.now() < going.until;

/** One click: the sound, the moment, and one receiver. `close`: seen from near. */
function follow(close = false) {
  const o = offered();
  dropLink();
  if (!o || o.kind === 'none') return;
  if (o.kind !== 'away') return hear(o, close);
  going = { ...o, close, until: performance.now() + FOLLOWS };
  askBand(o.band);
}
function hear({ f, mode, ms, kind }, close) {
  const kept = ms != null && keeps(ms), fresh = !inView(f);
  // Before the receiver opens, so that it starts at that moment.
  if (kept) { wentAt = performance.now(); seek((live() - ms) / 1000); } else if (!isLive()) seek(0);
  const r = openShared({ f, mode });
  if (!r) return;
  if (close) comeNear(f, MODES[mode].bw); else if (fresh) center(f);
  if (ms != null && !kept && kind !== 'over') toast(`That moment is no longer kept. This is ${spoken(f)} now.`);
  return r;
}
/** The station said how far back it reaches. After a change of band, that is the last thing to know. */
export function linkArrives() {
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
function closeCard() {
  const inside = card.contains(document.activeElement);
  card.hidden = true;
  if (inside) $('scope').focus({ preventScroll: true });
}
card.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); dropLink(); closeCard(); } });
/** The same button on a small card, for whoever is inside already. */
function drawCard(gift) {
  const key = keyOf(gift);
  if (gift?.kind === 'none') { dropLink(); gift = null; toast(NOT_HERE); }
  if (!gift) return card.hidden || closeCard();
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
function comeNear(f, wide) { const w = Math.max(40, wide * 4); glide(f - w / 2, w); }

/** A button with a title and a line under it, and what writes them. Every one turns the sound on. */
function bigButton(act) {
  const b = el('button', 'go', ICON.play), title = el('b'), why = el('span');
  b.append(title, why);
  b.onclick = () => { listen(true); act(); };
  return [b, (name, words) => { if (title.textContent !== name) title.textContent = name; if (why.textContent !== words) why.textContent = words; }];
}

/** The door stays as it is while people look at it: a button that moves is hard to click. */
export function drawWelcome() {
  const gift = offered(), giftKey = keyOf(gift);
  if ($('hello').hidden) return drawCard(gift);
  card.hidden = true;
  const silent = isSilent(), key = [silent, giftKey, station.band?.id].join('|');
  if (key !== shown) build(silent, gift);
  shown = key;
  shownGift = giftKey;
  if (gift && gift.kind !== 'none') tellGift(...GIFTS[gift.kind](gift));
  if (silent) return;
  if (best(() => true).length) busy = true;
  const words = !busy && listed() >= SURE ? 'This band is quiet right now. You hear the next one who starts.' : document.querySelector('meta[name=description]').content;
  if (about.textContent !== words) about.textContent = words;
}
function build(silent, gift) {
  const door = el('div'), go = (act, cls) => {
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
  $('hello').replaceChildren(door);
  door.querySelector('button').focus({ preventScroll: true });
}
