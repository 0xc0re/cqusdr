// The way into the settings for the rest of the page. They are a sixth of the program and most people
// never open them, so they come only when somebody is about to.
import { $, toast } from './util.js';

let there = null, coming = null, hooks = {};
export function setupSettings(more) { hooks = more; }
/** Fetch them. It is asked for again after a line that failed. */
export function fetchSettings() {
  coming ??= import('./settings.js').then((m) => { m.setupSettings(hooks); there = m; return m; }, () => { coming = null; });
  return coming;
}
let wanted = 0; // the newest wish counts, and closing takes it back
export async function openSettings(page, arg) {
  const mine = ++wanted, settings = there ?? await fetchSettings();
  if (!settings) return toast('The settings didn\'t come. Reload the page to try again.');
  if (mine === wanted) await settings.openSettings(page, arg);
}
export function shut() { wanted++; there?.shut(); }
export const isOpen = () => !$('set').hidden;
export const escape = () => there?.escape();
export const news = () => there?.news();
