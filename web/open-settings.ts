// The way into the settings for the rest of the page. They are a sixth of the program and most people
// never open them, so they come only when somebody is about to.
import { $, toast } from './util.js';
import type { Held } from './hold.js';
import type * as Settings from './settings.js';

let there: typeof Settings | null = null, coming: Promise<typeof Settings | undefined> | null = null, hooks: Settings.Hooks | null = null;
export function setupSettings(more: Settings.Hooks): void { hooks = more; }
/** Fetch them. It is asked for again after a line that failed. */
export function fetchSettings(): Promise<typeof Settings | undefined> {
  coming ??= import('./settings.js').then((m) => { if (hooks) m.setupSettings(hooks); there = m; return m; }, () => { coming = null; return undefined; });
  return coming;
}
let wanted = 0; // the newest wish counts, and closing takes it back
export async function openSettings(page?: string | true, arg?: string | number): Promise<void> {
  const mine = ++wanted, settings = there ?? await fetchSettings();
  if (!settings) return toast('The settings didn\'t come. Reload the page to try again.');
  if (mine === wanted) await settings.openSettings(page, arg);
}
/** Whether this visitor may open a page of them. They are fetched to know. */
export const mayOpen = async (page: string): Promise<boolean> => !!(await fetchSettings())?.mayOpen(page);
/** Help takes their place. Null if they aren't open. */
export const setSettingsAside = (): Held | null => isOpen() && there ? there.setAside() : null;
/** The page that is shown and those above it, nearest first, as places for Help. */
export const settingsPlaces = (): string[] => there?.places() ?? [];
/** Somebody else could be reading now. */
export function forgetSettings(): void { there?.forgetPrivate(); }
export function shut(): void { wanted++; there?.shut(); }
export const isOpen = (): boolean => !$('set').hidden;
export const escape = (): void => there?.escape();
export const news = (): void => there?.news();
