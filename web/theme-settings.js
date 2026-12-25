// Themes for everyone, looked after by the owner: a page of the settings.
import { save, store } from './state.js';
import { offers, refreshThemes, sample, setTheme, theme } from './themes.js';
import { el, text, toast } from './util.js';

const BIGGEST = 20 * 2 ** 20;
const WIDE = 270, HIGH = 170;
let busy = false, shown = null; // the page may be drawn anew while a file is on its way

async function ask(method, path, body) {
  try {
    const reply = await fetch(path, { method, body });
    if (reply.ok) return await reply.json();
    toast(await reply.text() || 'That did not work. Try again.');
  } catch { toast('The server can\'t be reached.'); }
  return null;
}

/** The page's contents. `row` and `act` build a line and a button the way all settings do. */
export function themesPage(row, act) {
  const list = el('div', 'looks'), note = el('div', 'keep'), file = el('input'), add = act('Choose a file', () => file.click(), busy);
  const label = () => { add.disabled = busy; add.textContent = busy ? 'Reading it…' : 'Choose a file'; };
  Object.assign(file, { type: 'file', accept: '.etheme,.tar.gz,.tgz', hidden: true });
  file.setAttribute('aria-label', 'Theme file');
  note.hidden = true;
  label();
  file.onchange = async () => {
    const [chosen] = file.files;
    file.value = '';
    if (!chosen || busy) return;
    if (chosen.size > BIGGEST) return toast('That file is too big. A theme may have 20 MB.');
    busy = true;
    label();
    const done = await ask('POST', `/api/themes?name=${encodeURIComponent(chosen.name)}`, chosen);
    busy = false;
    shown.label();
    if (!done) return;
    await refreshThemes(done.themes);
    shown.note.hidden = !done.notes.length;
    shown.note.replaceChildren(text('b', 'Not everything came along'), ...done.notes.map((n) => text('p', n)));
    shown.draw();
    toast(`${offers().find((t) => t.slug === done.slug)?.name ?? 'The theme'} is in everyone's menu now.`);
  };
  const wear = async (slug) => { store.theme = slug; save(); await setTheme(slug); draw(); };
  const draw = () => {
    const mine = offers().some((t) => t.slug === store.theme) ? store.theme : 'plain';
    list.replaceChildren(...offers().map(({ slug, name }) => {
      const card = el('div'), frame = el('div'), buttons = el('div', 'ctl');
      frame.setAttribute('aria-hidden', 'true');
      frame.style.minHeight = HIGH + 'px';
      theme(slug).then((t) => frame.replaceChildren(t ? sample(t, WIDE, HIGH) : text('p', 'It can\'t be shown.', 'why')));
      const use = act(mine === slug ? 'In use' : 'Use it here', () => wear(slug), mine === slug), gone = act('Remove', () => {
        // The file is not kept, so this can't be undone.
        if (gone.dataset.sure) return remove(slug, name);
        gone.dataset.sure = 'yes';
        gone.textContent = 'Remove for everyone';
      });
      use.setAttribute('aria-label', `${use.textContent}: ${name}`);
      gone.onblur = () => { delete gone.dataset.sure; gone.textContent = 'Remove'; };
      buttons.append(use, gone);
      card.append(frame, text('b', name), buttons);
      return card;
    }));
    if (!offers().length) list.replaceChildren(text('p', 'None yet. Windows have their plain look.', 'why'));
  };
  const remove = async (slug, name) => {
    const left = await ask('DELETE', `/api/themes/${encodeURIComponent(slug)}`);
    if (!left) return;
    await refreshThemes(left);
    draw();
    toast(`${name} is gone.`);
  };
  shown = { label, draw, note };
  draw();
  refreshThemes().then(draw);
  return [text('h3', 'Themes'), text('p', 'Frames for the windows, made for Enlightenment, a desktop of around the year 2000. Everyone picks their own in the menu. What is only for a desktop is left out.', 'why'), note, row('Add a theme', 'Its .etheme file, up to 20 MB', add, file), list];
}
