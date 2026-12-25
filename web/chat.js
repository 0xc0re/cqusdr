// Listeners writing to each other. Everything shown here was typed by strangers, so it only ever becomes text.
import { on, send } from './connection.js';
import { mayTidy, save, store } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { $, el, small, text, toast, utc } from './util.js';

const win = side('chat', 'Chat', 60, 320, 280, () => shutSide(win));
const said = el('div', 'said'), form = el('form', 'ask'), name = el('input'), words = el('input');
let lines = [];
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
  if (send('say', { name: name.value, text: words.value })) words.value = ''; else toast('Not connected right now. Trying to get back.');
};
win.body.append(said, form);

export function toggleChat() {
  if (win.on) return win.close();
  openSide(win);
  $('chatb').removeAttribute('data-new');
  draw();
  if (!small.matches) words.focus(); // or the keyboard would cover what was written
}
export function showChat(has) { $('chatb').hidden = !has; if (!has && win.on) win.close(); lines = []; }

on('said', (m) => {
  const fresh = m.lines.length === 1 && lines.length > 0 || m.lines.length === 1 && Date.now() - m.lines[0].at_ms < 5000;
  lines = [...lines.filter((l) => !m.lines.some((n) => n.id === l.id)), ...m.lines].slice(-50);
  if (win.on) draw(); else if (fresh) $('chatb').setAttribute('data-new', '');
});
on('unsaid', (m) => { lines = lines.filter((l) => l.id !== m.line); if (win.on) draw(); });

function draw() {
  const atEnd = said.scrollHeight - said.scrollTop - said.clientHeight < 40;
  said.replaceChildren(...lines.map((l) => {
    const p = el('p'), who = text('b', l.name);
    who.toggleAttribute('data-owner', l.owner);
    p.append(text('small', utc(l.at_ms)), ' ', who, l.owner ? text('small', ' owner') : '', ' ', l.text);
    if (mayTidy()) { const b = text('button', 'Remove'); b.onclick = () => send('unsay', { line: l.id }); p.append(' ', b); }
    return p;
  }));
  if (!lines.length) said.append(text('p', 'Nobody has written anything yet. Everyone who listens can read this.'));
  if (atEnd) said.scrollTop = said.scrollHeight;
}
