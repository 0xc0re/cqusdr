// The truth about the line and the radio, said where "Live" stands. One quiet place to look:
// nothing pops up for a hiccup.
import { behind, clockTime, isLive, lastRow, sinceRow } from './clock.js';
import { heardAgo, isOpen, isStopped } from './connection.js';
import { isOwner, station } from './state.js';
import { $, say } from './util.js';

/** Which kind of news it is, for the style: `ok` is live. */
type News = 'ok' | 'slow' | 'waiting' | 'silent' | 'cut';

const LATE = 2, ON_TIME = 1.5;              // seconds behind
const WAITING = 3000, GONE = 5000;          // milliseconds without a row of the waterfall
const ALIVE = 2500, HEARD = 1000;                          // the server says something every second
let shown: News | '' = '', soundAt: ClockMs = -Infinity, lateLooks = 0, saidLate = 0, looked: ClockMs = 0, awakeAt: ClockMs = 0;

/** Sound came from the radio, so it isn't silent whatever the waterfall does. */
export function sawSound(): void { soundAt = performance.now(); }

/** What to say, and which kind of news it is. */
function truth(now: ClockMs): [News, string] {
  if (isStopped()) return ['cut', 'Not connected'];
  if (!isOpen()) return ['cut', station.band ? 'Reconnecting' : 'Connecting'];
  if (!isLive()) return ['ok', 'Live'];
  // While the page slept nothing was drawn or counted; what came meanwhile is still to be read.
  const quiet = Math.min(sinceRow(), now - awakeAt);
  if (quiet >= WAITING && now - soundAt < HEARD) return ['slow', 'Slow connection'];
  // Nothing comes in between the two questions for the last row.
  if (quiet >= GONE && heardAgo() < ALIVE) return ['silent', lastRow() ? `No signal since ${clockTime(lastRow()!)}` : 'No signal'];
  if (quiet >= WAITING) return ['waiting', 'Waiting for the radio'];
  const late = behind();
  lateLooks = late > (shown === 'slow' ? ON_TIME : LATE) ? lateLooks + 1 : 0;
  if (lateLooks < 2) return ['ok', 'Live'];
  // The number follows a real change and doesn't go to and fro.
  if (shown !== 'slow' || Math.abs(late - saidLate) >= .8) saidLate = Math.round(late);
  return ['slow', `Slow connection, ${saidLate} s behind`];
}

const gone = $('gone'), line = gone.querySelector('span')!, look = gone.querySelector('button')!; // index.html has both
const AGAIN = line.textContent, NEVER = 'The radio has sent nothing so far. The sound comes by itself when it does.';

/** Called twice a second. */
export function drawLine(): void {
  const now = performance.now();
  if (now - looked > 3000) awakeAt = now;
  looked = now;
  const [kind, words] = truth(now), live = $('live');
  if (live.textContent !== words) live.textContent = words;
  // Another notice may be saying that no radio works at all.
  const other = $('silent');
  gone.hidden = kind !== 'silent' || !!other && !other.hidden;
  look.hidden = !isOwner();
  const tells = lastRow() ? AGAIN : NEVER;
  if (line.textContent !== tells) line.textContent = tells;
  if (kind === shown) return;
  document.documentElement.dataset.line = shown = kind;
  if (!gone.hidden) say(tells);
}

export function setupLine(lookAtRadio: () => void): void {
  look.onclick = () => lookAtRadio();
  drawLine();
}
