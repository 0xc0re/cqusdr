// The choice between Waterfall, Conversations and World. On a phone it is one button that opens the choice.
import { isShown, showTalk } from './talk.js';
import { save, station, store } from './state.js';
import { showWorld } from './world.js';
import { $, small } from './util.js';

const BUTTONS = { fall: 'vw', talk: 'vt', world: 'vg' }, box = $('views');

/** The one that is remembered, as far as this station has it. */
const chosen = () => store.talk ? 'talk' : store.world && station.features.has('world') ? 'world' : 'fall';

/** Show the view that was chosen, and what there is to choose from. */
export function showView() {
  const view = chosen();
  // One is left before the other begins, as each moves the windows.
  if (view !== 'talk' && isShown()) showTalk(false);
  showWorld(view === 'world');
  showTalk(view === 'talk');
  $('vg').hidden = !station.features.has('world');
  for (const [name, id] of Object.entries(BUTTONS)) $(id).setAttribute('aria-pressed', name === view);
  const name = $(BUTTONS[view]).textContent, words = box.querySelector('summary');
  words.textContent = name;
  words.setAttribute('aria-label', `View: ${name}`);
  box.hidden = false;
}
export function choose(view) {
  Object.assign(store, { talk: view === 'talk', world: view === 'world' });
  showView();
  save();
}

export function setupViews() {
  const fold = () => { box.open = !small.matches; };
  for (const [name, id] of Object.entries(BUTTONS)) $(id).onclick = () => {
    const inside = small.matches && box.contains(document.activeElement);
    choose(name);
    fold();
    if (inside) box.querySelector('summary').focus({ preventScroll: true });
  };
  small.addEventListener('change', fold);
  fold();
  addEventListener('pointerdown', (e) => { if (!e.target.closest?.('#views')) fold(); }, true);
  box.addEventListener('keydown', (e) => { if (e.key === 'Escape' && small.matches && box.open) { e.stopPropagation(); fold(); box.querySelector('summary').focus(); } });
}
