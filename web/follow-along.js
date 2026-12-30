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

let one = null; // { r, row, mine, moved }: whether it was opened here, and whether it was given its place here

/** The row that is open, or null. */
export const followed = () => one && receivers.includes(one.r) && isThere(one) ? one.row : null;
export const follower = () => followed() && one.r;
const isThere = ({ r, row, at }) => row.lane ? row.lane.r === r || Math.abs(r.f - at) < .5 : Math.abs(r.f - at) < .05;

export function openRow(row) {
  const { lane } = row, before = one && receivers.includes(one.r) ? one : null;
  // A receiver that is there already is the one, whatever mode it is in.
  const got = lane?.r ? { r: lane.r, fresh: false } : openWith(before?.r, lane ? signalOf(lane) : { decoder: row.decoder, f: row.f });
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
export function stopFollowing() {
  const was = one && receivers.includes(one.r) ? one : null;
  one = null;
  if (!was) return false;
  if (was.mine) was.r.acts.remove(); else if (was.moved) undock(was.r);
  return true;
}
