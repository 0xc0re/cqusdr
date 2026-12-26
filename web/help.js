// Keys and help: what can be done with a mouse, the keyboard or fingers, in a window of its own.
import { station } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { coarse, el, text } from './util.js';

const win = side('help', 'Keys and help', 110, 360, 440, () => shutSide(win));
const HAND = [['Click', 'Open a signal'], ['Drag sideways', 'Move along the band'], ['Drag up', 'Go back in time'], ['Scroll', 'Zoom'], ['Shift and drag', 'Grab a piece to loop and identify']];
const TOUCH = [['Tap', 'Open a signal'], ['Tap twice', 'Zoom in'], ['Two fingers', 'Zoom and move'], ['Drag up', 'Go back in time'], ['Pull a receiver up', 'It takes the whole screen']];
const KEYS = [['G', 'Go to a frequency'], ['/', 'Search'], ['P, held', 'Listen to what the pointer is on, without opening it'], ['Left, Right', 'Move along the band'], ['+, −, 0', 'Zoom, and the whole band'], ['Page Up, Page Down', 'From signal to signal'], ['Enter', 'Open it'], ['Ctrl+Z', 'Undo, while it is offered'], ['Escape', 'Close what is open']];

export function toggleHelp() {
  if (win.on) return win.close();
  openSide(win);
  const list = (all) => { const e = el('dl'); e.append(...all.flatMap(([key, what]) => [text('dt', key), text('dd', what)])); return e; };
  const keys = KEYS.filter(([key]) => key !== '/' || station.features.has('search'));
  win.body.replaceChildren(text('h3', 'On the waterfall'), list(coarse.matches ? TOUCH : HAND), ...(coarse.matches ? [] : [text('h3', 'Keys'), list(keys)]),
    text('p', 'Find, below the waterfall, looks for someone talking, scans, searches and shows every mode. Settings are behind the three dots.'));
}
