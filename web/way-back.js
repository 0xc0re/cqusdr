// The way back of a phone or a browser, for all that it closes instead of leaving the page. There is one entry
// of the history for all of them together, and only this module adds or takes it.
const layers = [];   // { name, back }, the one opened last at the end
let ours = false;    // whether the page stands on that entry
let leaving = false; // whether we asked to go back from it, which arrives later

/** While `name` is open, the way back calls `back` once. Called again, it lies on top. */
export function onWayBack(name, back) { drop(name); layers.push({ name, back }); settle(); }
/** It was closed by itself. Often something else opens in the same moment and takes the entry over, so that nothing has to move. */
export function offWayBack(name) { if (drop(name)) setTimeout(settle); }
function drop(name) { const i = layers.findIndex((l) => l.name === name); if (i >= 0) layers.splice(i, 1); return i >= 0; }

function settle() {
  if (leaving || ours === layers.length > 0) return;
  if (ours) { ours = false; leaving = true; return history.back(); }
  try { history.pushState(history.state, ''); ours = true; } catch { /* then the way back leaves the page */ }
}
addEventListener('popstate', () => {
  if (leaving) { leaving = false; return settle(); }
  if (!ours) return;
  ours = false;
  layers.pop()?.back();
  settle();
});
