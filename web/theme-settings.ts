// The themes everyone can choose from, looked after by the owner: a page of the settings.
import { act, ask, choose, labeled, lead, note, presently, redraw, row, tell } from './settings-kit.js';
import { offers, refreshThemes } from './themes.js';
import { text, toast } from './util.js';

const BIGGEST = 20 * 2 ** 20;
let busy = false, left: string[] = [];
export const forgetNotes = (): void => { left = []; };

async function add(chosen: File): Promise<void> {
  if (busy) return;
  if (chosen.size > BIGGEST) return toast('That file is too big. A theme may have 20 MB.');
  const had = new Set(offers().map((t) => t.slug));
  busy = true;
  redraw();
  const done = await ask('POST', `/api/themes?name=${encodeURIComponent(chosen.name)}`, chosen);
  busy = false;
  if (done.failed == null) {
    await refreshThemes(done.themes);
    left = done.notes;
    tell(`Everyone can choose ${offers().find((t) => t.slug === done.slug)?.name ?? 'the theme'} now.`, had.has(done.slug) ? undefined : () => remove(done.slug, 'As it was.'));
  }
  redraw();
}
async function remove(slug: string, words: string): Promise<void> {
  const all = await ask('DELETE', `/api/themes/${encodeURIComponent(slug)}`);
  if (all.failed != null) return;
  await refreshThemes(all);
  redraw();
  tell(words);
}
export function themesPage(): HTMLElement[] {
  const [button, file] = choose(busy ? 'Reading it…' : 'Choose a file', '.etheme,.tar.gz,.tgz', add, 'Theme file');
  button.disabled = busy;
  return [lead('Frames for the windows, made for Enlightenment, a desktop of around 2000.'),
    ...(left.length ? [note('Not everything came along', ...left)] : []), row('Add a theme', 'Its .etheme file, up to 20 MB', button, file),
    ...offers().map(({ slug, name }) => row(name, '', labeled(act('Remove', () => presently(`Removing ${name} for everyone.`, () => remove(slug, `${name} is gone.`))), `Remove ${name}`))),
    ...(offers().length ? [] : [text('p', 'None yet. Windows have their plain look.', 'why')])];
}
