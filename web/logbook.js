// The logbook, kept in this browser.
import { item, onOtherTab, save, store } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { el, text, toast } from './util.js';

const win = side('lg', 'Logbook', 70, 320, 160, () => shutSide(win));

export function toggleLogbook() { if (win.on) shutSide(win); else { openSide(win); draw(); } }
export function addLogEntry(entry) { store.log.unshift(item(entry)); save(); openSide(win); draw(); }

onOtherTab(() => { if (win.on) draw(); });
win.news = draw;

function draw() {
  if (!store.log.length) return win.body.replaceChildren('Nothing logged yet. Press “Log” on a receiver to note what you heard.');
  // A note that is being written keeps the keyboard.
  const at = document.activeElement, writing = win.body.contains(at) && at.entry, ends = writing && [at.selectionStart, at.selectionEnd];
  let day = '';
  win.body.replaceChildren(...store.log.flatMap((entry) => {
    const row = el('div', 'lr'), note = el('input'), remove = text('button', '×');
    note.entry = entry;
    note.value = entry.n;
    note.placeholder = 'Call sign, notes';
    note.setAttribute('aria-label', 'Note');
    note.oninput = () => { entry.n = note.value; save(); };
    remove.setAttribute('aria-label', 'Delete entry');
    remove.onclick = () => {
      const i = store.log.indexOf(entry);
      if (i < 0) return;
      store.log.splice(i, 1);
      draw(); save();
      toast('Deleted log entry', () => { store.log.splice(i, 0, entry); draw(); save(); });
    };
    row.append(text('span', entry.t), text('span', entry.f), text('span', entry.m), note, remove);
    // Entries from before the date was kept have none.
    const before = day;
    day = entry.d ?? (before && 'Without a date');
    return day === before ? [row] : [text('h3', day), row];
  }));
  const input = writing && [...win.body.querySelectorAll('input')].find((e) => e.entry === writing);
  if (input) { input.focus({ preventScroll: true }); input.setSelectionRange(...ends); }
}
