// The band buttons, asking the others before moving everyone, and voting.
import { on, send } from './connection.js';
import { isOwner, station } from './state.js';
import { $, el, say, text, toast } from './util.js';

let mine = null;      // the band this listener asked for
let counting = 0;     // the countdown on a vote
let voted = '';       // how our own question went
let drawn = '';       // what the buttons show

/** Whether another band than ours is on, too. Until then there is nothing to tell apart. */
const several = () => station.bands.some((b) => b.on && b.id !== station.band?.id);

export function drawBands() {
  const bar = $('bands'), more = el('details'), rest = el('div'), dots = several();
  // A button that is replaced between press and release never hears of the click.
  const now = JSON.stringify([station.bands.map((b) => [b.id, b.name, b.on]), station.band?.id]);
  if (now === drawn && bar.children.length) return;
  drawn = now;
  const buttons = station.bands.map((b) => {
    const e = text('button', b.name);
    e.setAttribute('aria-pressed', b.id === station.band?.id);
    e.dataset.range = rangeOf(b); // said by the style, as the name alone is what a screen reader needs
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
  const ham = buttons.filter((e, i) => HAM.test(station.bands[i].name)), others = buttons.filter((e) => !ham.includes(e));
  for (const [title, all] of [['Amateur radio', ham], ['Also here', others]]) {
    if (!all.length) continue;
    const group = el('div');
    group.append(...all);
    if (ham.length && others.length) rest.append(text('h2', title));
    rest.append(group);
  }
  more.append(open, rest);
  more.open = !!kept;
  bar.replaceChildren(more);
}
const HAM = /^\d+(\.\d+)? c?m$/;
/** Where a band is, in megahertz. */
const rangeOf = (b) => b.hi - b.lo < 60 ? `${+((b.lo + b.hi) / 2000).toFixed(3)} MHz` : `${+(b.lo / 1000).toFixed(2)} to ${+(b.hi / 1000).toFixed(2)}`;
addEventListener('pointerdown', (e) => { const open = $('bands').querySelector('details[open]'); if (open && !open.contains(e.target)) open.open = false; }, true);
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') $('bands').querySelector('details')?.removeAttribute('open'); });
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
