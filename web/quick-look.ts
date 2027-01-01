// Colors and theme in the menu behind the three dots, for whoever wants another look without the settings.
import { showRamp } from './look-picker.js';
import { news } from './open-settings.js';
import { about, names, strip } from './ramps.js';
import { receivers } from './receivers.js';
import { save, store } from './state.js';
import { offers, setTheme, themeNow } from './themes.js';
import { useRamp } from './tones.js';
import { redraw } from './view.js';
import { $ } from './util.js';

/** What the menu shows is read anew each time it opens, as both can change elsewhere. */
function fill(): void {
  const colors = $('qcolors'), theme = $('qtheme'), all = [{ slug: 'plain', name: 'Plain' }, ...offers()];
  if (!colors.length) colors.append(...names.map((id) => new Option(about(id).name, id)));
  colors.value = store.ramp;
  $('qstrip').style.background = strip(store.ramp);
  theme.replaceChildren(...all.map((t) => new Option(t.name, t.slug)));
  theme.value = themeNow();
  theme.parentElement!.hidden = all.length < 2; // its label, in index.html
}
export function setupQuickLook(): void {
  $('more').addEventListener('toggle', () => { if ($('more').open) fill(); });
  $('qcolors').onchange = () => {
    store.ramp = $('qcolors').value;
    useRamp();
    for (const r of receivers) r.drawing = null;
    showRamp();
    $('qstrip').style.background = strip(store.ramp);
    redraw();
    save();
  };
  $('qtheme').onchange = async () => {
    store.theme = $('qtheme').value;
    save();
    await setTheme(store.theme);
    news();
  };
}
