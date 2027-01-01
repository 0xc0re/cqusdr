// What the owner lets visitors do with receivers elsewhere: /api/elsewhere/visitors, which guests.rs in
// crates/server/src/elsewhere describes.
import { allPlaces, siteOf } from './elsewhere.js';
import { ask, kept } from './settings-kit.js';
import type { Site } from './elsewhere.js';

export const sharing = kept({
  load: () => ask('GET', '/api/elsewhere/visitors'),
  part: (reply) => ({ open: !!reply?.open, shared: reply?.shared ?? [] }),
  send: (from, to, reply) => ask('PUT', '/api/elsewhere/visitors', { revision: reply.revision, ...to }),
});
/** One that was put on the list from the map is no secret. */
export async function shareSite(place: Site): Promise<void> {
  const id = allPlaces().find((p) => siteOf(p) === siteOf(place))?.id;
  if (!id || !sharing.reply && !await sharing.refresh()) return;
  sharing.change(({ open, shared }) => ({ open, shared: shared.includes(id) ? shared : [...shared, id] }), '', { quiet: true });
}
