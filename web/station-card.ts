// All that is known of one station, inside Activity: when, where and how strong it was heard in the last day,
// and what it sent, as far as that is still kept.
import { live } from './clock.js';
import { newness, placeOf, recordsOf, version as dayVersion } from './day.js';
import { squareOf } from './grid.js';
import { heardFrom, nameOf, version } from './heard.js';
import { addLogEntry } from './logbook.js';
import { station as home } from './map-data.js';
import { bearing, kilometers } from './map-items.js';
import { whereFrom } from './map-panel.js';
import { openHeard } from './receivers.js';
import { rowFor, show, tagOf } from './rows.js';
import { station, store } from './state.js';
import { choose } from './views.js';
import { changes, isWatched, readCall } from './watch.js';
import { showHeard } from './world.js';
import { ago, day, el, mhz, small, text, utc, utcSeconds } from './util.js';
import type { Heard } from './day.js';
import type { Entry } from './heard.js';
import type { LatLon } from './map-view.js';
import type { EntryRow, Tag } from './rows.js';

/** A message, or a quarter of an hour of which only times and strength are known. */
type Spot = Pick<Heard, 'f' | 'band' | 'decoder' | 'first' | 'last' | 'snr' | 'times'> & { place: LatLon | null };
type Newness = NonNullable<ReturnType<typeof newness>>;
type Strong<T> = T & { snr: number };

const MOST_SAID = 100, MOST_PARTS = 100, LONGEST = 40, MINUTE = 60_000;
const SURE_KM = 500; // nearer than this a bearing says more than is known of the two places
export const card = el('section', 'about');
const head = el('div', 'title'), back = text('button', '‹ Back'), name = el('b'), tags = el('span', 'tags'), eye = text('button', 'Watch');
const body = el('div', 'all'), facts = el('dl'), acts = el('div', 'acts'), hear = text('button', 'Listen', 'go'), log = text('button', 'Add to logbook'), map = text('button', 'Show on map');
const plot = el('figure'), saidHead = text('h3', 'Messages'), said = el('div', 'sent'), partsHead = text('h3', 'Last 24 hours'), parts = el('div', 'quarters');
let call: string | null = null, drawn = '', filled = '', pointing = false, leave: () => void = () => {}, watching: (call: string, on: boolean) => void = () => {}, kept = new WeakMap<Entry, EntryRow>(), places: Spot[] = [];
export const cardIsOpen = (): boolean => call != null;

/** `gone` is called on the way back, and `turned` with a call sign that is to be watched for, or not. */
export function setupCard({ gone, turned }: { gone: () => void, turned: (call: string, on: boolean) => void }): void { leave = gone; watching = turned; }
card.hidden = true;
card.setAttribute('aria-label', 'Station');
back.setAttribute('aria-label', 'Back to the list');
back.onclick = () => leave();
eye.onclick = () => { if (call != null) watching(call.toUpperCase(), !isWatched(call.toUpperCase())); };
// The way back first, and only then out of the window.
card.onkeydown = (e) => { if (e.key === 'Escape') { e.stopPropagation(); leave(); } };
for (const list of [said, parts]) {
  list.onpointerenter = () => { pointing = true; };
  list.onpointerleave = () => { pointing = false; };
}
acts.append(hear, log, map);
head.append(back, name, tags, eye);
body.append(facts, acts, plot, saidHead, said, partsHead, parts);
card.append(head, body);

export function openCard(who: string, watchable: boolean): void {
  forgetCard();
  call = who;
  eye.hidden = !watchable;
  card.hidden = false;
  drawCard(true);
  body.scrollTop = 0;
}
/** Nothing of it stays in the page. */
export function forgetCard(): void {
  call = null;
  drawn = filled = '';
  pointing = false;
  kept = new WeakMap();
  places = [];
  card.hidden = true;
  name.textContent = '';
  for (const e of [tags, facts, plot, said, parts]) e.replaceChildren();
}

const strength = (snr: number | null | undefined): string => snr == null ? '' : `${Math.round(snr)} dB`.replace('-', '−');
const bandOf = (id: string | undefined): string => station.bands.find((b) => b.id === id)?.name ?? '';
export function drawCard(all?: boolean): void {
  if (call == null) return;
  const state = `${version} ${dayVersion} ${changes} ${station.band?.id} ${home.grid} ${Math.floor(live() / 1000)}`;
  if (all !== true && state === drawn) return;
  drawn = state;
  const sent = heardFrom(call), records = recordsOf(call);
  // One line for everything: a message, or a quarter of an hour of which only times and strength are known.
  const spots: Spot[] = [...sent.map((e) => ({ f: e.f, band: bandOf(e.band), decoder: e.decoder, first: e.ms, last: e.last, snr: e.snr, times: e.times, place: e.position })), ...records].sort((a, b) => b.last - a.last);
  const last = spots[0], fresh = station.band ? newness(call, station.band.name) : null, place = sent.find((e) => e.position)?.position ?? placeOf(call);
  const who = call, shown = call.slice(0, LONGEST);
  if (name.textContent !== shown) name.textContent = shown;
  tags.replaceChildren(...fresh ? [tagOf(newTag(call, fresh))] : []);
  const on = isWatched(call.toUpperCase());
  eye.setAttribute('aria-pressed', on);
  eye.title = on ? `Stop watching for ${shown}` : `Mark ${shown} in Activity whenever it is heard`;
  drawFacts(who, spots, records, place, fresh);
  // Only what this band has can be listened to, wherever it was heard last.
  const { band } = station, there = band && spots.find((s) => s.f >= band.lo && s.f <= band.hi);
  hear.hidden = !there;
  if (there) { hear.title = `Listen on ${mhz(there.f)} MHz, where it was last heard on ${band.name}`; hear.onclick = () => openHeard(there); }
  const sure = readCall(call.replace(/-\d{1,2}$/, '')); // without the number that APRS adds
  log.hidden = !last;
  if (last) { log.title = `With the time and frequency it was last heard: ${utc(last.last)} UTC, ${mhz(last.f)} MHz`; log.onclick = () => addLogEntry({ d: day(last.last), t: utcSeconds(last.last), f: mhz(last.f), m: nameOf(last.decoder), n: [shown, records.length && place && squareOf(place)].filter(Boolean).join(' '), ...(sure && { c: sure }) }); }
  places = place ? spots.filter((s) => s.place) : [];
  map.hidden = !station.features.has('world') || !place;
  map.onclick = () => {
    if (!place) return;
    const at = { ...places[0] ?? last, call: who, place };
    if (small.matches) document.querySelector<HTMLElement>('#act .cl')?.click(); // it would lie over the map
    choose('world');
    showHeard(at);
  };
  const now = `${version} ${dayVersion}`;
  if (now === filled || pointing && all !== true) return;
  filled = now;
  drawPlot(sent, records);
  drawSaid(sent);
  drawParts(records);
}

export const newTag = (who: string, { band, first, listened }: Newness): Tag => ({ kind: 'new', words: band ? `new on ${band}` : 'new', title: `First heard ${band ? `on ${band} ` : ''}at ${utc(first)} UTC, after ${hours(listened)} of listening${band ? ' there' : ''} without ${who.slice(0, LONGEST)} in the last 24` });
const hours = (ms: number): string => { const h = Math.floor(ms / 3600_000); return h === 1 ? '1 hour' : `${h} hours`; };

function drawFacts(who: string, spots: Spot[], records: Heard[], place: LatLon | null, fresh: Newness | null): void {
  const last = spots[0], all: [name: string, words: string][] = [];
  if (!last) return facts.replaceChildren(text('dt', 'Last heard'), text('dd', 'Longer ago than is kept'));
  const names = station.bands.length > 1 && last.band ? ` on ${last.band}` : '';
  all.push(['Last heard', [`${ago((live() - last.last) / 1000)}${names}`, `${mhz(last.f)} MHz`, nameOf(last.decoder), strength(last.snr)].filter(Boolean).join(', ')]);
  const where = whereFrom(place), turn = place && where && kilometers(home, place) >= SURE_KM && Math.round(bearing(home, place) * 180 / Math.PI + 360) % 360;
  if (place) all.push(['Where', [where && `${where}${Number.isFinite(turn) && turn !== false ? ` (${turn}°)` : ''}`, records.length ? squareOf(place) : `${place.lat.toFixed(2)}, ${place.lon.toFixed(2)}`].filter(Boolean).join(', ')]);
  const counted = records.length ? records : spots, times = counted.reduce((n, s) => n + s.times, 0), first = Math.min(...counted.map((s) => s.first));
  all.push(['Heard', `${times === 1 ? 'once' : `${times.toLocaleString('en')} times`}, ${times === 1 ? 'at' : 'since'} ${utc(first)} UTC`]);
  if (fresh) all.push(['New', newTag(who, fresh).title]);
  const best = counted.filter((s): s is Strong<Spot> => s.snr != null).sort((a, b) => b.snr - a.snr)[0];
  if (best && times > 1) all.push(['Strongest', `${strength(best.snr)} at ${utc(best.first)} UTC${best.band ? ` on ${best.band}` : ''}`]);
  // Only words change, so that they can be read out or copied meanwhile.
  if ([...facts.querySelectorAll('dt')].map((e) => e.textContent).join() !== all.map(([n]) => n).join()) facts.replaceChildren(...all.flatMap(([n]) => [text('dt', n), el('dd')]));
  facts.querySelectorAll('dd').forEach((e, i) => { const words = all[i]![1].replaceAll(' dB', '\u00a0dB'); if (e.textContent !== words) e.textContent = words; }); // there is a dd for each
}

/** How strong it was over time: each message, and before them the best of each quarter of an hour. */
function drawPlot(sent: Entry[], records: Heard[]): void {
  const messages = sent.filter((e): e is Strong<Entry> => e.snr != null).slice(0, MOST_SAID), covered = (r: Heard): boolean => messages.some((e) => e.last >= r.first - 1000 && e.ms <= r.last + 1000 && bandOf(e.band) === r.band);
  const points = [...messages.map((e) => ({ from: e.last, to: e.last, snr: e.snr, words: `${utc(e.last)} UTC, ${strength(e.snr)}` })),
    ...records.filter((r): r is Strong<Heard> => r.snr != null && !covered(r)).slice(0, MOST_PARTS).map((r) => ({ from: r.first, to: r.last, snr: r.snr, words: `${span(r)} UTC, ${r.band}, ${r.times > 1 ? 'at best ' : ''}${strength(r.snr)}` }))];
  const from = Math.min(...points.map((p) => p.from)), to = Math.max(...points.map((p) => p.to));
  plot.hidden = points.length < 2 || to - from < MINUTE / 2;
  if (plot.hidden) return plot.replaceChildren();
  const levels = points.map((p) => p.snr), low = Math.floor((Math.min(...levels) - 1) / 5) * 5, high = Math.max(low + 10, Math.ceil((Math.max(...levels) + 1) / 5) * 5);
  const box = el('div', 'dots'), across = (ms: SignalMs): number => (ms - from) / (to - from) * 100;
  box.setAttribute('role', 'img');
  box.setAttribute('aria-label', `Strength from ${utc(from)} to ${utc(to)} UTC, between ${strength(Math.min(...levels))} and ${strength(Math.max(...levels))}`);
  box.append(text('small', strength(high)), text('small', strength(low)), ...points.map((p) => {
    const dot = el('i');
    dot.title = p.words;
    Object.assign(dot.style, { left: `${across(p.from)}%`, width: `${across(p.to) - across(p.from)}%`, bottom: `${(p.snr - low) / (high - low) * 100}%` });
    return dot;
  }));
  const under = el('figcaption');
  under.append(text('span', utc(from)), text('span', 'Strength, UTC'), text('span', utc(to)));
  plot.replaceChildren(box, under);
}

function drawSaid(sent: Entry[]): void {
  saidHead.hidden = false;
  if (!sent.length) return said.replaceChildren(text('p', `None in the last ${store.rollOff} minutes. Older ones aren't kept here.`));
  show(said, sent.slice(0, MOST_SAID).map((e) => rowFor(kept, e)), true);
}

const span = (r: Heard): string => utc(r.first) === utc(r.last) ? utc(r.first) : `${utc(r.first)}–${utc(r.last)}`;
function drawParts(records: Heard[]): void {
  partsHead.hidden = parts.hidden = !records.length;
  const rows = records.slice(0, MOST_PARTS).map((r) => {
    const row = el('div', 'quarter');
    row.append(text('time', span(r)), text('span', `${r.band} ${nameOf(r.decoder)}`, 'bd'), text('span', mhz(r.f), 'fq'), text('span', r.times > 1 ? `${r.times} times` : 'once', 'ti'), text('span', strength(r.snr), 'db'));
    return row;
  });
  parts.replaceChildren(...rows, ...records.length > rows.length ? [text('p', `And ${records.length - rows.length} earlier ones.`)] : []);
}
