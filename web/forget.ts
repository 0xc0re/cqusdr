// What may have been private goes when somebody else could be reading: at the end of a session, on signing out
// and in, and when the owner looks as a visitor does. The page isn't loaded again then, so whatever keeps words
// of others has to be named here.
import { forgetActivity } from './activity.js';
import { forgetCaptions } from './captions.js';
import { forgetDay } from './day.js';
import { forgetAsked } from './elsewhere.js';
import { forgetGallery } from './gallery.js';
import { closeClips } from './grab.js';
import { forgetHeard } from './heard.js';
import { forgetLinks } from './link-out.js';
import { forgetMarkers } from './marker-window.js';
import { forgetSettings } from './open-settings.js';
import { forgetOverview } from './overview.js';
import { emptyReceivers } from './receivers.js';
import { forgetSearch } from './search.js';
import { forgetKept } from './settings-kit.js';
import { forgetTalk } from './talk.js';
import { forgetTraces } from './traces.js';
import { redraw } from './view.js';
import { forgetWords } from './words.js';
import { forgetPlaces } from './world.js';

export function forgetPrivate(): void {
  for (const forget of [forgetHeard, forgetWords, forgetSearch, forgetTalk, forgetCaptions, forgetPlaces, forgetDay, forgetActivity, forgetTraces, closeClips, forgetGallery, emptyReceivers, forgetMarkers, forgetKept, forgetAsked, forgetOverview, forgetLinks, forgetSettings, redraw]) forget();
}
