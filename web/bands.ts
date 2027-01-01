// The band buttons, asking the others before moving everyone, and voting.
import { on, send } from './connection.js';
import { mayDo, station, theBand } from './state.js';
import { $, el, hit, readTab, say, text, toast, writeTab } from './util.js';
import type { Band } from './state.js';

let mine: string | null = null;      // the band this listener asked for
let counting = 0;     // the countdown on a vote
let voted = '';       // how our own question went
let drawn = '';       // what the buttons show

/** Whether another band than ours is on, too. Until then there is nothing to tell apart. */
const several = (): boolean => station.bands.some((b) => b.on && b.id !== station.band?.id);

export function drawBands(): void {
  const bar = $('bands'), more = el('details'), rest = el('div'), dots = several();
  // A button that is replaced between press and release never hears of the click.
  const now = JSON.stringify([station.bands.map((b) => [b.id, b.name, b.on, b.own]), station.band?.id]);
  if (now === drawn && bar.children.length) return;
  drawn = now;
  const buttons = station.bands.map((b) => {
    const e = text('button', b.name);
    e.setAttribute('aria-pressed', b.id === station.band?.id);
    // Said by the style, as the name alone is what a screen reader needs.
    e.dataset.range = dots && b.on && b.id !== station.band?.id ? 'On now, moves nobody' : rangeOf(b);
    if (dots && b.on) {
      e.dataset.on = '';
      e.setAttribute('aria-label', `${b.name}, on now`);
      e.title = b.id === station.band?.id ? 'On now' : 'On now. It opens at once and moves nobody.';
    }
    e.onclick = () => { more.open = false; ask(station.bands.find((q) => q.id === b.id) ?? b); };
    return e;
  });
  // One button for all of them, called by the band that is on.
  const name = station.band?.name ?? 'Band', open = text('summary', name), kept = bar.querySelector('details')?.open;
  open.setAttribute('aria-label', `Band: ${name}`);
  const ham = buttons.filter((e) => HAM.test(e.textContent)), others = buttons.filter((e) => !ham.includes(e));
  for (const [title, all] of [['Amateur radio', ham], ['Also here', others]] as const) {
    if (!all.length) continue;
    const group = el('div');
    group.append(...all);
    if (ham.length && others.length) rest.append(text('h2', title));
    rest.append(group);
  }
  more.append(open, rest);
  rest.prepend(text('p', ''));
  more.open = !!kept;
  bar.replaceChildren(more);
  drawRule();
}
/** Whom another band moves, and whether they are asked: who is here, and what happens. With several radios
 *  the page knows only how many are at the station, not at each radio. */
function whatHappens(): [who: string, what: string] {
  if (station.band?.own && station.role !== 'owner') return ['This band is the owner\'s own.', 'Only they can change it.'];
  const others = station.listeners - 1, atOnce = station.features.has('open_bands') || station.role === 'owner' || mayDo('band');
  if (others < 1) return ['Nobody else is here.', 'The band changes at once.'];
  if (several()) return ['Others may be on that radio.', atOnce ? 'If so, a change moves them at once.' : 'If so, they vote, 10 s at most.'];
  if (others === 1) return ['1 other is here.', atOnce ? 'A change moves them at once.' : 'They vote on a change, 10 s at most.'];
  return [`${others} others are here.`, atOnce ? 'A change moves them at once.' : 'They vote on a change, 10 s at most.'];
}
/** Only the words, as the buttons stay while somebody presses them. */
export function drawRule(): void {
  const p = $('bands').querySelector('details p');
  if (!p) return;
  const [who, what] = whatHappens();
  if (p.textContent !== `${who} ${what}`) p.replaceChildren(text('b', who), ` ${what}`);
}
const HAM = /^\d+(\.\d+)? c?m$/;
/** Where a band is, in megahertz. */
const rangeOf = (b: Band): string => b.hi - b.lo < 60 ? `${+((b.lo + b.hi) / 2000).toFixed(3)} MHz` : `${+(b.lo / 1000).toFixed(2)} to ${+(b.hi / 1000).toFixed(2)}`;
addEventListener('pointerdown', (e) => { const open = $('bands').querySelector<HTMLDetailsElement>('details[open]'); if (open && !open.contains(hit(e))) open.open = false; }, true);
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') $('bands').querySelector('details')?.removeAttribute('open'); });
const capital = (words: string): string => words.charAt(0).toUpperCase() + words.slice(1);
const nameOf = (id: string): string => station.bands.find((b) => b.id === id)?.name ?? id;

export function ask(b: Band): void {
  // With its radio in trouble, another one may have the band.
  if (b.id === station.band?.id && b.on !== false) return;
  mine = b.id;
  if (!send('ask_band', { band: b.id })) toast('Not connected right now. Trying to get back.');
}

on('band_asked', (m) => {
  if (m.band === mine) {
    const others = station.listeners - 1;
    // With several bands on, only the server knows how many are asked.
    const who = several() ? 'listeners it would move' : others === 1 ? 'other listener' : `${others} other listeners`;
    return toast(`Asking the ${who} about ${nameOf(m.band)}…`);
  }
  // index.html has all of these in it.
  const box = $('vote'), [yes, no] = box.querySelectorAll('button'), left = box.querySelector('output')!;
  const words = `${capital(m.by)} would like to move everyone to ${nameOf(m.band)}. Is that all right?`;
  box.querySelector('span')!.textContent = words;
  say(words);
  let seconds = m.seconds;
  const show = () => { left.textContent = `${seconds} s`; };
  const answer = (value: boolean): void => { send('vote', { ask: m.ask, yes: value }); hideVote(); };
  yes!.onclick = () => answer(true);
  no!.onclick = () => answer(false);
  clearInterval(counting);
  counting = setInterval(() => { if (--seconds <= 0) hideVote(); else show(); }, 1000);
  show();
  box.hidden = false;
});
export function hideVote(): void { clearInterval(counting); $('vote').hidden = true; }

on('band_answer', (m) => {
  hideVote();
  const all = m.yes + m.no, count = all ? `${m.yes} of ${all} agreed. ` : '';
  if (m.moved) { if (mine && all) voted = count; } else toast(`${count || 'Nobody answered. '}You stay on ${theBand().name}.`);
  if (!m.moved) mine = null;
});

const KEY = 'cqusdr-band';
/** After a reload or a lost connection, go back to our own band if it is still on. Anywhere else would mean asking for it. */
export function comeBack(): void {
  const last = readTab(KEY), b = station.bands.find((q) => q.id === last);
  if (b?.on) ask(b);
}
export function rememberBand(): void { writeTab(KEY, theBand().id); }

/** Say who moved the radio, unless it was simply this listener or it is the same band after a new start. `was` is the id of the last. */
export function announce(by: string, band: Band, was: string | undefined): void {
  if (voted) toast(`${voted}This is ${band.name}.`);
  else if (mine !== band.id && was !== band.id) toast(`${capital(by)} moved the radio to ${band.name}. Your windows for the last band are kept.`);
  voted = '';
  mine = null;
  hideVote();
}
