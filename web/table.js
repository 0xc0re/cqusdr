// Files that the page makes for the listener: tables for a spreadsheet, and plain text.
import { el } from './util.js';

/** A cell that begins like a formula gets a mark in front, since anyone can send one by radio. */
function cell(v) {
  const s = String(v ?? '').replace(/\s+/g, ' ').trim();
  return `"${(/^[=+\-@]/.test(s) && !/^-?[\d.]+$/.test(s) ? `'${s}` : s).replaceAll('"', '""')}"`;
}
const file = (words, type, name) => {
  const link = el('a');
  link.href = URL.createObjectURL(new Blob([words], { type }));
  link.download = `${name} ${new Date().toISOString().slice(0, 16).replace('T', ' ').replace(':', '')} UTC.${type === 'text/csv' ? 'csv' : 'txt'}`;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
};
/** `lines` are lists of cells, the first of them the headings. The time is added to `name`. */
export const saveAsTable = (name, lines) => file(lines.map((l) => l.map(cell).join(',')).join('\r\n'), 'text/csv', name);
export const saveAsText = (name, words) => file(words, 'text/plain', name);
/** When something was sent, as a table has it. */
export const stamp = (ms) => new Date(ms).toISOString().slice(0, 19).replace('T', ' ');
