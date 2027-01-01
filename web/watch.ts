// The call signs somebody watches for, kept in this browser, and how one is found in what was read.
// Activity marks them and notify.ts tells of them.
import { save, store } from './state.js';

export const MOST = 30;
const LONGEST = 12;
/** With a digit and a letter behind it. One that ends in a star stands for all that begin so. */
const WHOLE = /^[A-Z\d]+(\/[A-Z\d]+)*$/, BEGINNING = /^[A-Z\d]{2,}\*$/;
/** Whether a word can be a call sign: not a report such as 5NN, nor a square such as FN42, nor RR73. */
const isCall = (word: string): boolean => /^(?=.*\d)[A-Z\d]{3,}[A-Z]$/.test(word);
/** Goes up when the list changes. */
export let changes = 0;

/** What was typed, as it is kept, or null if it can't be a call sign. */
export function readCall(typed: unknown): string | null {
  const call = String(typed).trim().toUpperCase();
  return call.length >= 3 && call.length <= LONGEST && (WHOLE.test(call) && /\d[A-Z\d]*[A-Z]$/.test(own(call)) || BEGINNING.test(call)) ? call : null;
}
export const watched = (): string[] => Object.keys(store.watch).filter((c) => readCall(c) === c).slice(0, MOST);
export const isWatched = (call: string): boolean => watched().includes(call);
/** False when the list is full. */
export function watch(call: string, on = true): boolean {
  if (on && !isWatched(call) && watched().length >= MOST) return false;
  store.watch = { ...store.watch };
  if (on) store.watch[call] = Date.now(); else delete store.watch[call];
  changes++;
  save();
  return true;
}
export function setWatched(calls: string[]): void {
  store.watch = Object.fromEntries(calls.map((c) => [c, store.watch[c] ?? Date.now()]));
  changes++;
  save();
}

/** What comes before or after a stroke, as in K1ABC/P, differs from day to day. The longest part is whose it is. */
const own = (call: string): string => call.split('/').reduce((a, b) => b.length > a.length ? b : a);
/** Which of `calls` is in the words, or ''. Whole words only: K1AB is not K1ABC. */
export function findCall(words: string, calls: string[]): string {
  if (!calls.length) return '';
  const groups = words.toUpperCase().split(/[^A-Z\d/]+/).map((w) => w.split('/'));
  return calls.find((call) => {
    if (!call.endsWith('*')) { const mine = own(call); return groups.some((g) => g.includes(mine)); }
    const begins = call.slice(0, -1);
    return groups.some((g) => g.some(isCall) && g.some((w) => w.startsWith(begins)));
  }) ?? '';
}
