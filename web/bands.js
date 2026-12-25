// The band buttons, asking the others before moving everyone, and voting.
import { on, send } from './connection.js';
import { isOwner, station } from './state.js';
import { $, el, say, small, text, toast } from './util.js';

let mine = null;      // the band this listener asked for
let counting = 0;     // the countdown on a vote
let voted = '';       // how our own question went
let drawn = '';       // what the buttons show

/** Whether another band than ours is on, too. Until then there is nothing to tell apart. */
const several = () => station.bands.some((b) => b.on && b.id !== station.band?.id);

export function drawBands() {
  const bar = $('bands'), more = el('details'), rest = el('div'), room = () => bar.scrollWidth <= bar.clientWidth, dots = several();
  // A button that is replaced between press and release never hears of the click.
  const now = JSON.stringify([station.bands.map((b) => [b.id, b.name, b.on]), station.band?.id, bar.clientWidth, small.matches]);
  if (now === drawn && bar.children.length) return;
  drawn = now;
  const buttons = station.bands.map((b) => {
    const e = text('button', b.name);
    e.setAttribute('aria-pressed', b.id === station.band?.id);
    if (dots && b.on) {
      e.dataset.on = '';
      e.setAttribute('aria-label', `${b.name}, on now`);
      e.title = b.id === station.band?.id ? 'On now' : 'On now. It opens at once and moves nobody.';
    }
    e.onclick = () => { more.open = false; ask(station.bands.find((q) => q.id === b.id) ?? b); };
    return e;
  });
  if (small.matches) {
    // One button for all of them, called by the band that is on.
    const name = station.band?.name ?? 'Band', open = text('summary', name);
    open.setAttribute('aria-label', `Band: ${name}`);
    rest.append(...buttons);
    more.append(open, rest);
    return bar.replaceChildren(more);
  }
  bar.replaceChildren(...buttons);
  if (room()) return;
  // What doesn't fit goes behind a button, never the band that is on.
  more.append(text('summary', 'More'), rest);
  bar.append(more);
  for (const e of buttons.filter((b) => b.getAttribute('aria-pressed') !== 'true').reverse()) {
    if (room()) break;
    rest.prepend(e);
  }
}
addEventListener('pointerdown', (e) => { const open = $('bands').querySelector('details[open]'); if (open && !open.contains(e.target)) open.open = false; }, true);
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') $('bands').querySelector('details')?.removeAttribute('open'); });
let wide = 0;
new ResizeObserver(() => { const w = $('bands').clientWidth; if (w !== wide) { wide = w; if (station.band) drawBands(); } }).observe($('bands'));
const nameOf = (id) => station.bands.find((b) => b.id === id)?.name ?? id;

export function ask(b) {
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
  const box = $('vote'), [yes, no] = box.querySelectorAll('button'), left = box.querySelector('output');
  box.querySelector('span').textContent = `${m.by} would like to move everyone to ${nameOf(m.band)}. Is that all right?`;
  say(box.querySelector('span').textContent);
  let seconds = m.seconds;
  const show = () => { left.textContent = `${seconds} s`; };
  const answer = (value) => { send('vote', { ask: m.ask, yes: value }); hideVote(); };
  yes.onclick = () => answer(true);
  no.onclick = () => answer(false);
  clearInterval(counting);
  counting = setInterval(() => { if (--seconds <= 0) hideVote(); else show(); }, 1000);
  show();
  box.hidden = false;
});
export function hideVote() { clearInterval(counting); $('vote').hidden = true; }

on('band_answer', (m) => {
  hideVote();
  const all = m.yes + m.no, count = all ? `${m.yes} of ${all} agreed. ` : '';
  if (m.moved) { if (mine && all) voted = count; } else toast(`${count || 'Nobody answered. '}You stay on ${station.band.name}.`);
  if (!m.moved) mine = null;
});

const KEY = 'cqusdr-band';
/** After a reload or a lost connection, go back to our own band if it is still on. Anywhere else would mean asking for it. */
export function comeBack() {
  const last = sessionStorage.getItem(KEY), b = station.bands.find((q) => q.id === last);
  if (b?.on) ask(b);
}
export function rememberBand() { sessionStorage.setItem(KEY, station.band.id); }

/** Say who moved the radio, unless it was simply this listener or it is the same band after a new start. */
export function announce(by, band, was) {
  if (voted) toast(`${voted}This is ${band.name}.`);
  else if (mine !== band.id && was !== band.id) toast(`${by} moved the radio to ${band.name}. Your windows for the last band are kept.`);
  voted = '';
  mine = null;
  hideVote();
}
