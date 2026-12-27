// Listeners writing to each other. Everything shown here was typed by strangers, so it only ever becomes text.
import { on, send } from './connection.js';
import { onTold } from './link.js';
import { show } from './rows.js';
import { mayTidy, save, store } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { $, el, small, text, toast, utc } from './util.js';

const win = side('chat', 'Chat', 60, 320, 280, () => shutSide(win));
const said = el('div', 'said'), form = el('form', 'ask'), name = el('input'), words = el('input');
let lines = [];
let unanswered = [], refused = []; // what was sent, oldest first, and what waits for the field to be empty
Object.assign(name, { placeholder: 'Name', maxLength: 20, value: store.name, autocomplete: 'nickname' });
Object.assign(words, { placeholder: 'Write to everyone listening', maxLength: 200, autocomplete: 'off' });
name.setAttribute('aria-label', 'Your name, if you like');
words.setAttribute('aria-label', 'Your message');
said.setAttribute('role', 'log');
name.onchange = () => { store.name = name.value.trim(); save(); };
form.append(name, words, text('button', 'Send'));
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
}
win.body.append(said, form);

export function toggleChat() {
  if (win.on) return win.close();
  openSide(win);
  $('chatb').removeAttribute('data-new');
  draw();
  if (!small.matches) words.focus(); // or the keyboard would cover what was written
}
export function showChat(has) { $('chatb').hidden = !has; if (!has && win.on) win.close(); lines = []; if (has) unanswered = []; }

on('said', (m) => {
  const fresh = m.lines.length === 1 && lines.length > 0 || m.lines.length === 1 && Date.now() - m.lines[0].at_ms < 5000;
  m.lines.forEach(answered);
  lines = [...lines.filter((l) => !m.lines.some((n) => n.id === l.id)), ...m.lines].slice(-50);
  if (win.on) draw(); else if (fresh) $('chatb').setAttribute('data-new', '');
});
on('unsaid', (m) => { lines = lines.filter((l) => l.id !== m.line); if (win.on) draw(); });

const rows = new WeakMap(), nobody = text('p', 'Nobody has written anything yet. Everyone who listens can read this.');
/** A line keeps its row, so that the keyboard stays on it, and what was read aloud isn't read again. */
function rowOf(l) {
  const may = mayTidy(), known = rows.get(l);
  if (known?.may === may) return known;
  const p = el('p'), who = text('b', l.name);
  who.toggleAttribute('data-owner', l.owner);
  p.append(text('small', utc(l.at_ms)), ' ', who, l.owner ? text('small', ' owner') : '', ' ', l.text);
  if (may) { const b = text('button', 'Remove'); b.onclick = () => send('unsay', { line: l.id }); p.append(' ', b); }
  p.may = may;
  rows.set(l, p);
  return p;
}
function draw() { show(said, lines.length ? lines.map(rowOf) : [nobody]); }
