// Keys and help: what can be done with a mouse, the keyboard or fingers, in a window of its own.
import { canRelief } from './relief.js';
import { station } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { coarse, el, small, tap, text } from './util.js';

const win = side('help', 'Keys and help', 110, 360, 440, () => shutSide(win));
const HAND = [['Click', 'Open a signal'], ['Drag sideways', 'Move along the band'], ['Drag up', 'Go back in time'], ['Scroll', 'Zoom'], ['Scroll, click or pull a digit', 'Tune a receiver by that digit'], ['Right button on a digit', 'Make those after it 0'], ['Shift and drag', 'Grab a piece to loop and identify']];
const TALK = [['Click a row', 'Follow that signal and read all it sent'], ['Click a mode', 'Only signals of that mode'], ['CQ', 'Only calls to anyone'], ['/', 'Find a call sign or a word'], ['Up, Down', 'From signal to signal'], ['Escape', 'Stop following']];
const VOICES = [['Click words', 'Hear them again'], ['Click a lane\'s name', 'Listen there'], ['+, −', 'Less time, more time'], ['Arrow keys', 'From lane to lane, and along the words']];
const TALK_TOUCH = [['Tap a row', 'Follow that signal and read all it sent'], ['Tap a mode', 'Only signals of that mode'], ['CQ', 'Only calls to anyone']];
const VOICES_TOUCH = [['Tap words', 'Hear them again'], ['Tap a lane\'s name', 'Listen there'], ['Two fingers', 'More time, or less']];
const TOUCH = [['Tap', 'Open a signal'], ['Tap twice', 'Zoom in'], ['Two fingers', 'Zoom and move'], ['Drag up', 'Go back in time'], ['Pull a receiver up', 'It takes the whole screen']];
const LAND = [['Pull it towards you', 'Go back in time'], ['Click a hill', 'Open that signal, at that moment'], ['Right button, up or down', 'Lean the land'], ['Up, Down', 'The same with the keys']];
const LAND_TOUCH = [['Pull it towards you', 'Go back in time'], ['Tap a hill', 'Open that signal, at that moment'], ['Two fingers up or down', 'Lean the land']];
const WINDOWS = [['Drag the title to an edge', 'Dock the window there, beside the band'], ['Onto a docked one', 'Share its place, or become a tab of it'], ['Double-click the title', 'Dock it, or let it float'], ['Drag a border', 'More room for one side'], ['Escape, while dragging', 'Leave it as it was']];
const READS = [['Click a call sign', 'Follow what it sends, and what is sent to it'], ['Up, Down', 'From call sign to call sign'], ['Enter', 'Follow it']];
const READS_TOUCH = [['Tap a row', 'Follow who sent it, and what is sent to them']];
const KEYS = [['G', 'Go to a frequency'], ['/', 'Search'], ['P, held', 'Listen to what the pointer is on, without opening it'], ['Left, Right', 'Move along the band'], ['+, −, 0', 'Zoom, and the whole band'], ['Page Up, Page Down', 'From signal to signal'], ['Enter', 'Open it'], ['Ctrl+Z', 'Undo, while it is offered'], ['Escape', 'Close what is open']];

export function toggleHelp() {
  if (win.on) return win.close();
  openSide(win);
  const list = (all) => { const e = el('dl'); e.append(...all.flatMap(([key, what]) => [text('dt', key), text('dd', what)])); return e; };
  const keys = KEYS.filter(([key]) => key !== '/' || station.features.has('search'));
  win.body.replaceChildren(text('h3', 'On the waterfall'), list(coarse.matches ? TOUCH : HAND), text('h3', 'In decoded text'), list(coarse.matches ? READS_TOUCH : READS), text('h3', 'In Activity'), list([[coarse.matches ? 'Tap a station' : 'Click a station', 'All that is known of it'], ['Type a call sign', 'Find it, or watch for it. VK9* is all that begin so']]), text('h3', 'In Conversations'), list(coarse.matches ? TALK_TOUCH : TALK), text('h3', 'In Conversations, only voice'), list(coarse.matches ? VOICES_TOUCH : VOICES), ...canRelief() ? [text('h3', 'In 3D'), list(coarse.matches ? LAND_TOUCH : LAND)] : [], ...(small.matches ? [] : [text('h3', 'Windows'), list(WINDOWS)]), ...(coarse.matches ? [] : [text('h3', 'Keys'), list(keys)]),
    text('p', 'Find, below the waterfall, looks for someone talking, scans, searches and shows every mode. ' + tap('Click a frequency in the chat to tune there. ') + 'Settings are behind the three dots.'));
}
