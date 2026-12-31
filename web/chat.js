// Listeners writing to each other. Everything shown here was typed by strangers, so it only ever becomes text.
import { allMarks, tuneTo } from './bookmarks.js';
import { on, send } from './connection.js';
import { mentioned } from './frequencies.js';
import { onTold } from './link.js';
import { receivers, selected } from './receivers.js';
import { show } from './rows.js';
import { under } from './signals.js';
import { mayDo, save, station, store } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { $, day, el, mhz, small, text, toast, utc } from './util.js';

const win = side('chat', 'Chat', 60, 360, 320, () => {
  shutSide(win);
  clearInterval(looking);
  if (!unread().length) since = null;
});
const said = el('div', 'said'), form = el('form', 'ask'), name = el('input'), hear = el('button', 'hear'), words = el('input');
let lines = [], looking = 0;
let unanswered = [], refused = []; // what was sent, oldest first, and what waits for the field to be empty
Object.assign(name, { placeholder: 'Name', maxLength: 20, value: store.name, autocomplete: 'nickname' });
Object.assign(words, { placeholder: 'Write to everyone listening', maxLength: 200, autocomplete: 'off' });
name.setAttribute('aria-label', 'Your name, if you like');
words.setAttribute('aria-label', 'Your message');
said.setAttribute('role', 'log');
name.onchange = () => { store.name = name.value.trim(); save(); if (win.on) draw(); };
hear.type = 'button';
form.append(name, hear, words, text('button', 'Send'));
form.onsubmit = (e) => {
  e.preventDefault();
  if (!words.value.trim()) return;
  if (!send('say', { name: name.value, text: words.value })) return toast('Not connected right now. Trying to get back.');
  unanswered.push({ name: name.value, text: words.value });
  words.value = '';
  putBack();
};
words.onchange = putBack;
/** What the server refused goes into the field again, but never over what was written since. */
function putBack() { if (!words.value.trim() && refused.length) words.value = refused.shift(); }

// The server doesn't say which message it refuses. But it answers them in order, those it takes with the
// line itself, so it is the oldest without an answer. These are its words in chat.rs and session.rs.
const REFUSALS = ['That is a lot at once. Wait a moment.', 'There is nothing in that message.', 'There is no chat here.'];
onTold((why) => {
  if (!REFUSALS.includes(why) || !unanswered.length) return false;
  const free = !words.value.trim();
  refused.push(unanswered.shift().text);
  putBack();
  toast(`${why} ${free ? 'Your message is back in the field.' : 'Your message comes back when the field is empty.'}`);
  return true;
});
/** A line as the server writes it: see tidy in chat.rs. */
const tidied = (line, most) => [...line.replace(/[\p{Cc}\u200B-\u200F\u2028-\u202E\u2060-\u2069\uFEFF]/gu, ' ').trim().split(/\s+/).join(' ')].slice(0, most).join('')
  .replace(/([\u0300-\u036F\u0483-\u0489\u1AB0-\u1AFF\u20D0-\u20FF]{2})[\u0300-\u036F\u0483-\u0489\u1AB0-\u1AFF\u20D0-\u20FF]+/g, '$1');
function answered({ name: by, text: line }) {
  const i = unanswered.findIndex((m) => tidied(m.text, 200) === tidied(line, 200) && (tidied(m.name, 20) || 'Visitor') === by);
  unanswered.splice(0, i + 1);
  return i >= 0;
}

// ---------- what you hear ----------
const heardNow = () => receivers.find((r) => r.solo) ?? (selected && !selected.mute ? selected : receivers.find((r) => !r.mute)) ?? selected;
function showHeard() {
  const r = heardNow(), what = r ? `${mhz(r.f)} ${r.mode}` : '';
  hear.hidden = !r;
  if (!r || hear.textContent === `+ ${what}`) return;
  hear.textContent = `+ ${what}`;
  hear.setAttribute('aria-label', `Add what you hear to the message: ${what}`);
  hear.title = 'Add what you hear to the message';
}
hear.onclick = () => {
  const r = heardNow();
  if (!r) return showHeard();
  const known = allMarks().findLast((m) => m.mode === r.mode && Math.abs(m.f - r.f) < .05)?.n ?? under(r.f, 0)?.name;
  const from = words.selectionStart ?? words.value.length, to = words.selectionEnd ?? from, before = words.value.slice(0, from), after = words.value.slice(to);
  const what = `${/\S$/.test(before) ? ' ' : ''}${mhz(r.f)} MHz ${r.mode}${known ? ` (${known})` : ''}${/^\s/.test(after) ? '' : ' '}`;
  if (before.length + what.length + after.length > words.maxLength) return toast(`There is no room for it. A message has at most ${words.maxLength} letters.`);
  words.setRangeText(what, from, to, 'end');
  words.focus();
};
win.body.append(said, form);
win.news = () => { draw(); look(); };

export function toggleChat() {
  if (win.on) return win.close();
  openSide(win);
  draw();
  // It begins where the unread ones do, or at the end.
  said.scrollTop = fresh.isConnected ? fresh.offsetTop - said.offsetTop : said.scrollHeight;
  look();
  showHeard();
  looking = setInterval(showHeard, 500);
  if (!small.matches) words.focus(); // or the keyboard would cover what was written
}
/** Who may remove lines has changed. */
export function redrawChat() { if (win.on) draw(); }
export function showChat(has) { $('chatb').hidden = !has; if (!has && win.on) win.close(); lines = []; mine.clear(); if (has) unanswered = []; count(); }

// ---------- what is unread ----------
// Read is what was in sight at the end of the list, in a window that is open on a page that can be seen.
let since = null; // the unread ones begin after this moment, and stay marked until the window is closed
const mine = new Set(); // lines from here
const unread = () => lines.filter((l) => l.at_ms > store.chatRead && !mine.has(l.id));
const isAtEnd = () => said.scrollHeight - said.scrollTop - said.clientHeight < 40;
const isWatching = () => win.on && !document.hidden && isAtEnd();
function readAll() {
  const last = lines.at(-1)?.at_ms ?? 0;
  if (last > store.chatRead) { store.chatRead = last; save(); }
}
function look() { if (isWatching()) readAll(); count(); }
function count() {
  const n = unread().length, b = $('chatb');
  if (n) b.setAttribute('data-new', n); else b.removeAttribute('data-new');
  if (n) b.setAttribute('aria-label', `Chat, ${n} unread`); else b.removeAttribute('aria-label');
}
said.addEventListener('scroll', look, { passive: true });
document.addEventListener('visibilitychange', () => { if (win.on) look(); });

on('said', (m) => {
  // What was written before somebody's first visit is no news to them.
  if (!m.lines.length) { store.chatRead ||= 1; return save(); }
  if (!store.chatRead) {
    const [first] = m.lines, isNow = m.lines.length === 1 && Date.now() - first.at_ms < 5000;
    store.chatRead = isNow ? first.at_ms - 1 : m.lines.at(-1).at_ms;
    save();
  }
  const watching = isWatching(), had = unread().length, own = m.lines.filter(answered);
  for (const l of own) mine.add(l.id);
  lines = [...lines.filter((l) => !m.lines.some((n) => n.id === l.id)), ...m.lines].slice(-50);
  if (!watching && !had && unread().length) since = store.chatRead;
  if (win.on) draw();
  if (win.on && own.length) said.scrollTop = said.scrollHeight;
  if (watching) readAll();
  look();
});
on('unsaid', (m) => { lines = lines.filter((l) => l.id !== m.line); if (win.on) draw(); count(); });

// ---------- the lines ----------
const rows = new WeakMap(), days = new Map(), nobody = text('p', 'Nobody has written anything yet. Everyone who listens can read this.'), fresh = text('p', 'New', 'cut new');
/** Whether somebody is spoken to: by the whole name, or by one word of it, as in "Good morning Ann". */
function isTo(name, line) {
  const letters = (s) => s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean), said = letters(line), whole = letters(name);
  if (!whole.length || name === 'Visitor') return false;
  return whole.some((w) => w.length > 2 && said.includes(w)) || whole.join('').length > 1 && ` ${said.join(' ')} `.includes(` ${whole.join(' ')} `);
}
/** The words, with buttons for the frequencies in them. */
function withFrequencies(line, bands) {
  const out = [];
  let from = 0;
  for (const m of mentioned(line, bands)) {
    const b = text('button', line.substr(m.at, m.length), 'fq');
    b.title = `Tune to ${mhz(m.f)} MHz${m.mode ? ` ${m.mode}` : ''} on ${m.band.name}`;
    b.onclick = () => {
      tuneTo(m);
      // On a phone this window lies over the receiver.
      if (small.matches && win.on && selected && Math.abs(selected.f - m.f) < .01) toast(`Receiver ${selected.id} is on ${mhz(m.f)} MHz ${selected.mode}.`);
    };
    out.push(line.slice(from, m.at), b);
    from = m.at + m.length;
  }
  return [...out, line.slice(from)].filter((part) => part !== '');
}
/** A line keeps its row, so that the keyboard stays on it, and what was read aloud isn't read again. */
function rowOf(l, bands, key) {
  const known = rows.get(l);
  if (known?.key === key) return known;
  const p = el('p'), who = text('b', l.name);
  who.toggleAttribute('data-owner', l.owner);
  p.append(text('small', utc(l.at_ms)), ' ', who, l.owner ? text('small', ' owner') : '', ' ', ...withFrequencies(l.text, bands));
  p.toggleAttribute('data-you', !mine.has(l.id) && l.name !== store.name && isTo(store.name, l.text));
  if (mayDo('chat')) { const b = text('button', 'Remove'); b.onclick = () => send('unsay', { line: l.id }); p.append(' ', b); }
  p.key = key;
  rows.set(l, p);
  return p;
}
function dayRow(at_ms) {
  const d = day(at_ms);
  if (!days.has(d)) days.set(d, text('p', `${new Date(at_ms).toLocaleDateString('en-GB', { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' })}, UTC`, 'cut'));
  return days.get(d);
}
function draw() {
  const bands = [station.band, ...station.bands.filter((b) => b.id !== station.band?.id)].filter(Boolean);
  const key = JSON.stringify([mayDo('chat'), store.name, station.band?.id, bands.map((b) => [b.name, b.lo, b.hi])]);
  const first = since != null && lines.find((l) => l.at_ms > since && !mine.has(l.id)), out = [];
  let last = day(Date.now());
  for (const l of lines) {
    if (day(l.at_ms) !== last) out.push(dayRow(l.at_ms));
    last = day(l.at_ms);
    if (l === first) out.push(fresh);
    out.push(rowOf(l, bands, key));
  }
  show(said, out.length ? out : [nobody]);
}
