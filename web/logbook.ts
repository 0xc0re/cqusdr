// The logbook, kept in this browser.
import { adif, callOf } from './adif.js';
import { item, onOtherTab, save, store } from './state.js';
import { saveAsAdif, saveAsTable } from './table.js';
import { openSide, shutSide, side } from './windows.js';
import { el, text, toast } from './util.js';
import type { Kept, LogEntry } from './state.js';

const win = side('lg', 'Logbook', 70, 320, 200, () => shutSide(win));
const saving = el('div', 'sorts'), asAdif = text('button', 'Save as ADIF'), asTable = text('button', 'Save as CSV'), list = el('div');
asAdif.title = 'For logging programs: entries with a call sign and a date';
asTable.title = 'For a spreadsheet: every entry';
asAdif.onclick = () => {
  const { text: words, left } = adif(store.log), out = left.call + left.date + left.both, some = store.log.length - out;
  if (some) saveAsAdif('Logbook', words);
  const why = [[left.call, 'without a call sign'], [left.date, 'without a date'], [left.both, 'with neither a call sign nor a date']].filter(([n]) => n).map(([n, what]) => `${n} ${what}`).join(', ');
  const hint = left.call ? ' A call sign counts if the note begins with it.' : '';
  toast(`${some ? `Saved ${entries(some)} as ADIF.` : 'Nothing was saved.'}${out ? ` Left out ${out}: ${why}.${hint}` : ''}`, null, out ? 12_000 : 7000);
};
asTable.onclick = () => {
  saveAsTable('Logbook', [['Date (UTC)', 'Time (UTC)', 'MHz', 'Mode', 'Call sign', 'Note'], ...store.log.map((e) => [e.d, e.t, e.f, e.m, callOf(e), e.n])]);
  toast(`Saved ${entries(store.log.length)} as CSV.`);
};
saving.append(asAdif, asTable);
win.body.append(saving, list);
const entries = (n: number): string => n === 1 ? '1 entry' : `${n.toLocaleString('en')} entries`;

export function toggleLogbook(): void { if (win.on) shutSide(win); else { openSide(win); draw(); } }
export function addLogEntry(entry: Omit<LogEntry, 'id'>): void { store.log.unshift(item(entry)); save(); openSide(win); draw(); }

onOtherTab(() => { if (win.on) draw(); });
win.news = draw;

const notes = new Map<Kept<LogEntry>, HTMLInputElement>(); // the field for the note of each entry
function draw(): void {
  saving.hidden = !store.log.length;
  if (!store.log.length) return list.replaceChildren('Nothing logged yet. Press “Log” on a receiver to note what you heard.');
  // A note that is being written keeps the keyboard.
  const at = document.activeElement, from = at instanceof HTMLInputElement && win.body.contains(at) ? at : null, writing = from && [...notes].find(([, note]) => note === from)?.[0], ends: [number | null, number | null] = [from?.selectionStart ?? null, from?.selectionEnd ?? null];
  notes.clear();
  let day = '';
  list.replaceChildren(...store.log.flatMap((entry) => {
    const row = el('div', 'lr'), note = el('input'), remove = text('button', '×');
    notes.set(entry, note);
    note.value = String(entry.n ?? '');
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
    row.append(text('span', String(entry.t ?? '').slice(0, 5)), text('span', String(entry.f ?? '')), text('span', String(entry.m ?? '')), note, remove);
    // Entries from before the date was kept have none.
    const before = day;
    day = typeof entry.d === 'string' ? entry.d : before && 'Without a date';
    return day === before ? [row] : [text('h3', day), row];
  }));
  const input = writing && notes.get(writing);
  if (input) { input.focus({ preventScroll: true }); input.setSelectionRange(...ends); }
}
