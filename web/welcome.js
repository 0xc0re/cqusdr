// The front door: what a visitor sees first. Every choice is something really on the band now, or what
// somebody shared with them.
import { listen } from './audio.js';
import { ask as askBand } from './bands.js';
import { isLive, keeps, live, seek } from './clock.js';
import { onTold } from './link.js';
import { MODES, isVoice, reads } from './modes.js';
import { openChoice, openShared } from './receivers.js';
import { dropLink, offered, spoken } from './share.js';
import { best, chart, listed, worth } from './signals.js';
import { openSignIn } from './sign-in.js';
import { isSilent } from './silent.js';
import { station } from './state.js';
import { center, glide, inView, wholeBand } from './view.js';
import { $, ICON, el, mhz, text, toast } from './util.js';

const SURE = 4; // lists of signals, one a second, before a band is called quiet
let shown = '', shownFor = '', offers = [], closed = () => {}, chosen = () => {};

/** `whenClosed` runs when a visitor goes in without choosing, and `whenChosen` when a choice opened something. */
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

/** One click: the sound, the moment, and one receiver. `close`: seen from as near as the door's other choices. */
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

const EDGE = 15; // kilohertz. Nearer to the end of the band Morse can be heard, but often not read
const inside = (s) => s.f - station.band.lo >= EDGE && station.band.hi - s.f >= EDGE;
const here = (s) => `On ${mhz(s.f)} MHz right now.`;
/** What can be offered, in this order: how to find the best ones of each kind, and what to call them. */
const KINDS = [
  { find: () => best((m, s) => s.name && !reads(m)), title: (s) => `Listen to ${s.name}`, why: here },
  { find: () => best(isVoice), title: () => 'Listen to people talking', why: (s) => `A voice conversation on ${mhz(s.f)} MHz right now.` },
  { find: () => best((m) => m === 'AM'), title: () => 'Hear a broadcast station', why: () => 'Voice or music, straight off the antenna.' },
  { find: () => best((m) => m === 'WFM'), title: () => 'Hear a local FM station', why: here },
  { find: () => [chart()].filter(Boolean), title: () => 'Watch a weather chart arrive', why: () => 'Drawn line by line from its sound, as ships receive it.' },
  { find: () => { const all = best((m) => m === 'CW'); return [...all.filter(inside), ...all]; }, title: () => 'Hear Morse code', why: () => 'Someone is sending it by hand or by computer right now.' },
];
const free = (kind, others) => kind.find().find((s) => !others.some((o) => Math.abs(o.f - s.f) < .7));

function choices() {
  const out = [];
  for (const kind of KINDS) {
    const s = free(kind, out.map((o) => o.s));
    if (s) out.push({ kind, s });
  }
  return out.slice(0, 3);
}

/** The buttons stay where they are, but one that turned out to lead to hum, or to people who left, leads
 *  to something better of its kind. Returns false when there is nothing left to put there. */
function refresh() {
  return offers.every((o) => {
    if (o.s.decoder === 'fax') return true;
    const now = worth(o.s), s = free(o.kind, offers.filter((q) => q !== o).map((q) => q.s));
    if (s && now < worth(s) * .6) { o.s = s; o.write(); }
    return now || s;
  });
}

export function drawWelcome() {
  const gift = offered(), giftKey = keyOf(gift);
  if ($('hello').hidden) return drawCard(gift);
  card.hidden = true;
  const silent = isSilent(), told = giftKey === shownGift;
  // Once there is something to choose, leave it alone: buttons that move are hard to click.
  if (told && gift && gift.kind !== 'none') tellGift(...GIFTS[gift.kind](gift));
  if (told && !silent && offers.length && shown && shownFor === station.band?.id && refresh()) return;
  const list = silent ? [] : choices(), key = silent ? 'silent' : list.length ? 'some' : listed() < SURE ? 'none' : 'quiet';
  if (told && !list.length && key === shown && shownFor === station.band?.id) return;
  shown = key;
  shownFor = station.band?.id;
  shownGift = giftKey;
  offers = list;
  const door = el('div'), go = (act, cls) => {
    const [b, write] = bigButton(() => { $('hello').hidden = true; act(); });
    if (cls) b.classList.add(cls);
    door.append(b);
    return write;
  };
  door.append(text('h2', station.name), text('p', silent ? 'No radio is working here right now. The sound comes by itself when one does. If this is your station, sign in and set up a radio.'
    : key === 'quiet' ? 'This band is quiet right now. Click anything bright to hear it.' : document.querySelector('meta[name=description]').content));
  if (gift?.kind === 'none') door.append(text('p', NOT_HERE, 'lost')); else if (gift) {
    tellGift = go(() => {
      chosen();
      follow(true);
    }, 'gift');
    tellGift(...GIFTS[gift.kind](gift));
  }
  for (const o of offers) {
    const write = go(() => { dropLink(); const { s } = o; chosen(); openChoice(s); comeNear(s.f, s.hi - s.lo); });
    o.write = () => write(o.kind.title(o.s), o.kind.why(o.s));
    o.write();
  }
  if (silent) {
    const own = text('button', 'Sign in', 'own');
    own.onclick = () => { closeWelcome(); openSignIn(); };
    door.append(own);
  } else if (!offers.length) {
    const write = go(() => { dropLink(); wholeBand(); closed(); });
    if (key === 'quiet') write('Turn the sound on', 'Then whatever you click is heard at once.'); else write('Start listening', 'Then click anything bright on the band to hear it.');
  }
  const skip = text('button', 'Look around', 'skip');
  skip.onclick = closeWelcome;
  door.append(skip);
  $('hello').replaceChildren(door);
  door.querySelector('button').focus({ preventScroll: true });
}
