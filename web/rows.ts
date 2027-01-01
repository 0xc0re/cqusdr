// One decoded message as a row: when, who, what and how strong. Used by a receiver's window and by Activity.
import { nameOf } from './heard.js';
import { el, mhz, text } from './util.js';
import type { Entry } from './heard.js';

/** A row on the screen. `drawn` is what it shows. */
export type EntryRow = HTMLElement & { drawn?: string };
/** Small words behind a message, such as "new". */
export type Tag = { words: string, title: string, kind: string };

const CALL = /\b(?:[A-Z0-9]{1,3}\/)?(?:[A-Z]{1,2}|[0-9][A-Z])[0-9]{1,2}[A-Z]{1,4}(?:\/[A-Z0-9]{1,4})?\b/g;
const clock = (ms: SignalMs): string => new Date(ms).toISOString().slice(11, 19);

export const isCQ = (e: Pick<Entry, 'stream' | 'text'>): boolean => !e.stream && /^\s*CQ\b/.test(e.text);

/** Where in some words call signs are: pairs of place and call sign. */
export const callsIn = (words: string): [number, string][] => [...words.matchAll(CALL)].map((m) => [m.index, m[0]]);

/** The words, with call signs standing out. Always text, never markup. */
function say(box: Element, e: Entry, times: number): void {
  const words = e.stream ? e.text.replace(/\s+/g, ' ').trimStart() : e.text;
  const out: (string | Node)[] = [];
  let from = 0;
  const strong = (at: number, length: number): void => { if (at > from) out.push(words.slice(from, at)); out.push(text('b', words.substr(at, length))); from = at + length; };
  const sender = e.from ? words.indexOf(e.from) : -1;
  if (sender >= 0) strong(sender, e.from!.length);
  else if (!e.from) for (const m of words.matchAll(CALL)) strong(m.index, m[0].length);
  if (from < words.length) out.push(words.slice(from));
  box.replaceChildren(...out);
  if (times > 1) box.append(text('small', ` ${times} times`));
}

/** A row keeps itself for as long as its entry lives, so a click never hits a row that was just replaced.
 *  `kept` is a Map or a WeakMap. `times` is how often the same was said, if that is more than the entry itself knows. */
export function rowFor(kept: { get(e: Entry): EntryRow | undefined, set(e: Entry, row: EntryRow): unknown }, e: Entry, open?: ((e: Entry) => void) | null, times = e.times): EntryRow {
  let row = kept.get(e);
  if (!row) {
    row = el(open ? 'button' : 'div', 'hr');
    row.append(text('time', clock(e.ms)));
    if (open) { row.append(text('span', nameOf(e.decoder), 'md')); row.title = e.decoder === 'gallery' ? 'Look at it in the gallery' : 'Listen there'; row.onclick = () => open(e); }
    row.append(el('span', 'ws'));
    if (open) row.append(text('span', mhz(e.f), 'fq'));
    row.append(el('span', 'db'));
    row.classList.toggle('call', isCQ(e));
    kept.set(e, row);
  }
  const drawn = `${e.version} ${times}`;
  if (row.drawn !== drawn) {
    row.drawn = drawn;
    say(row.querySelector('.ws')!, e, times); // both were made above
    row.querySelector('.db')!.textContent = e.snr == null ? '' : `${Math.round(e.snr)} dB`.replace('-', '−');
  }
  return row;
}

/** Put these behind the words of a row that rowFor() made. */
export function tagRow(row: EntryRow, tags: Tag[]): void {
  const box = row.querySelector('.ws')!, old = [...box.querySelectorAll('.tag')];
  if (old.map((t) => t.textContent).join() === tags.map((t) => t.words).join()) return;
  for (const t of old) t.remove();
  box.append(...tags.flatMap((t) => [' ', tagOf(t)]));
}
export function tagOf({ words, title, kind }: Tag): HTMLElement { const t = text('em', words, `tag ${kind}`); t.title = title; return t; }

/** Make `list` show exactly these rows, touching only what changed, and stay at the end if it was there, unless it `stays` where it is. */
export function show(list: Element, rows: HTMLElement[], stays = false): void {
  const follow = !stays && list.scrollHeight - list.scrollTop - list.clientHeight < 40;
  const wanted = new Set<Node>(rows);
  for (const old of [...list.childNodes]) if (!wanted.has(old)) old.remove();
  rows.forEach((row, i) => { if (list.children[i] !== row) list.insertBefore(row, list.children[i] ?? null); });
  let before = '';
  for (const row of rows) {
    const time = row.firstChild;
    if (!(time instanceof HTMLElement) || time.tagName !== 'TIME') continue;
    row.classList.toggle('same', time.textContent === before);
    before = time.textContent;
  }
  if (follow) list.scrollTop = list.scrollHeight;
}
