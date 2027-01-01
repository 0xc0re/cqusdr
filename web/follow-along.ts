// The one receiver that goes along from row to row in Conversations. It has a place at the right, and on a phone the
// whole screen. What somebody opened before stays where it is.
import { isOn, listen } from './audio.js';
import { dockRight, isDocked, undock } from './dock.js';
import { slotOf } from './families.js';
import { signalOf } from './lanes.js';
import { openWith, pick, receivers } from './receivers.js';
import { follow } from './reader.js';
import { center, inView } from './view.js';
import { goWhole } from './whole.js';
import { small } from './util.js';
import type { Row } from './on-air.js';
import type { Receiver } from './receivers.js';

/** `at`: where it was tuned to for the row. `mine`: it was opened here, and `moved`: it was given its place here. */
let one: { r: Receiver, row: Row, at: Khz, mine: boolean, moved: boolean } | null = null;

/** The row that is open, or null. */
export const followed = (): Row | null => one && receivers.includes(one.r) && isThere(one) ? one.row : null;
export const follower = (): Receiver | null => followed() && one ? one.r : null;
const isThere = ({ r, row, at }: { r: Receiver, row: Row, at: Khz }): boolean => row.lane ? row.lane.r === r || Math.abs(r.f - at) < .5 : Math.abs(r.f - at) < .05;

export function openRow(row: Row): void {
  const { lane } = row, before = one && receivers.includes(one.r) ? one : null;
  // A receiver that is there already is the one, whatever mode it is in.
  const got: { r: Receiver, fresh: boolean } | null = lane?.r ? { r: lane.r, fresh: false } : openWith(before?.r, lane ? signalOf(lane) : { mode: null, decoder: row.decoder, f: row.f });
  if (!got) return;
  const { r } = got, same = before?.r === r;
  if (lane?.r) { if (r.icon) r.acts.restore(); if (r.mute) r.acts.mute(); pick(r); }
  if (!r.mute && !isOn()) listen(true);
  one = { r, row, at: r.f, mine: got.fresh || same && before.mine, moved: same ? before.moved : !small.matches && !isDocked(r) };
  const call = slotOf(row.family) ? row.call : '';
  if (r.reads && (call || r.reader.follow)) follow(r, call);
  if (small.matches) goWhole(r); else dockRight(r);
  if (!inView(row.f)) center(row.f);
}
/** Follow nobody. A receiver that was opened for it goes, and another gets back to where it was. */
export function stopFollowing(): boolean {
  const was = one && receivers.includes(one.r) ? one : null;
  one = null;
  if (!was) return false;
  if (was.mine) was.r.acts.remove(); else if (was.moved) undock(was.r);
  return true;
}
