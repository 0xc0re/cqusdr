// What stands on the map: the card about one thing, the buttons to zoom, and what is shown.
import { clockTime, playhead } from './clock.js';
import { DAY, hasPlaces, HOUR, summary, version } from './day.js';
import { age, audible, bearing, count, isHere, kilometers, LAYERS, setWithin, show, shown } from './map-items.js';
import { heardSquares } from './grid.js';
import { station as place } from './map-data.js';
import { card as receiverCard, cardIsAt, countPlaces, fillCard, fillLine, isOnlyNow, isPlace, openCard, setupReceivers, showOnlyNow, showReceivers } from './map-receivers.js';
import { allMarkers, isMarked, KINDS, together } from './markers.js';
import { isPlaying, playButton, setupPlay } from './play-day.js';
import { openAt } from './receivers.js';
import { hasElsewhere, isOwner, save, station } from './state.js';
import { $, clamp, el, keysOf, mhz, say, text } from './util.js';
import type { Farthest } from './day.js';
import type { Item, Spot } from './map-items.js';
import type { SiteThere } from './map-receivers.js';
import type { LatLon } from './map-view.js';
import type { Marker } from './markers.js';
import type { Past } from './play-day.js';

/** What can be chosen on the map, and then has the card. `layer` tells them apart, and isPast() the last. */
export type Chosen = Item | Marker | SiteThere | Past;
/** How far back the map looks: its name, how long that is, and in words. */
type Range = [name: string, ms: number, words: string];
/** What the map does for the buttons. `fly` goes to somebody who was heard, and `goTo` to a place. */
type Hooks = {
  zoom: (by: number) => void, whole: () => void, redraw: () => void, fly: (who: Farthest) => void, goTo: (to: LatLon) => void,
  /** The playing of a day has begun. */
  began: () => void,
  editMarker: (m: Marker) => void, openMarkers: () => void,
};

const DIRECTIONS = ['north', 'northeast', 'east', 'southeast', 'south', 'southwest', 'west', 'northwest'];
const direction = (r: number): string => DIRECTIONS[(Math.round(r / Math.PI * 4) + 8) % 8]!; // one of the eight
const card = el('section'), bar = el('div'), list = el('div');
const name = el('b'), kind = el('small'), words = text('p', '', 'words'), moves = el('p'), far = el('p'), listen = text('button', 'Listen', 'go'), page = text('a', 'Open its page', 'go'), next = text('button', ''), edit = text('button', 'Change');
let item: Chosen | null = null, beside: Marker[] = [], drawn = '', open: (on: boolean) => void = () => {}, changed = () => {}, change: Hooks['editMarker'] = () => {}, manage = () => {};
export const chosen = (): Chosen | null => item;
/** Somebody on the day that is played, and not on the map as it is now. */
const isPast = (i: Chosen): i is Past => 'past' in i;

const near = el('div');
near.id = 'near';
near.hidden = true;
near.setAttribute('aria-hidden', true);
const nearName = el('b'), nearWords = el('span');
near.append(nearName, nearWords);

const RANGES: [Range, Range, Range] = [['Now', 600_000, 'in the last 10 minutes'], ['Last hour', HOUR, 'in the last hour'], ['Last day', DAY, 'in the last day']];
const ranges = el('div', 'seg'), line = text('button', ''), days = el('div');
let range: Range = RANGES[1], chosenByHand = false, farthest: Farthest | null = null, summed = '';
/** How far back the map looks. Someone who has not chosen sees the last hour, or the day if nobody was heard since. */
function look(back: Range): void {
  range = back;
  setWithin(range[1]);
  for (const b of ranges.children) b.setAttribute('aria-pressed', b.textContent === range[0]);
  if (item?.layer === 'contacts' && !isPast(item) && playhead() - item.at > range[1]) choose(null);
  changed();
  sumUp();
}
/** All of the last day, as it is when the day has been played. */
function lookBack(): void { chosenByHand = true; look(RANGES[2]); }
/** Look back far enough to see who was heard at that time. */
export function lookTo(ms: SignalMs): void { if (playhead() - ms > range[1] - 60_000) lookBack(); }
/** What the day was like, in one line. */
export function sumUp(): void {
  fillLine();
  const now = playhead(), state = `${version} ${range[0]} ${place.grid} ${Math.floor(now / 10_000)}`, of = (back: Range) => summary(now - back[1], now + 5000);
  if (state === summed) return;
  summed = state;
  const all = of(range);
  if (!chosenByHand && range === RANGES[1] && !all.placed && hasPlaces()) { chosenByHand = true; return look(RANGES[2]); }
  farthest = all.farthest;
  const words = !hasPlaces() ? 'Nobody has said where they are yet. News comes every 15 seconds where FT8 is on.'
    : !all.count ? `Nobody was heard ${range[2]}.`
      : `${all.count.toLocaleString('en')} ${all.count === 1 ? 'station' : 'stations'} ${range[2]}.${farthest ? ` Farthest: ${howFar(farthest.km)}, at ${clockTime(farthest.last)}${farthest.band ? ` on ${farthest.band}` : ''}.` : ''}`;
  if (line.textContent !== words) line.textContent = words;
  line.disabled = !farthest;
  line.title = farthest ? `Go to ${farthest.call}` : '';
}

export function setupPanel({ zoom, whole, redraw, fly, goTo, began, editMarker, openMarkers }: Hooks): void {
  changed = redraw;
  change = editMarker;
  manage = openMarkers;
  card.id = 'about';
  card.hidden = true;
  card.setAttribute('aria-label', 'What this is');
  const head = el('header'), shut = text('button', '×', 'cl');
  shut.setAttribute('aria-label', 'Close');
  shut.onclick = () => { choose(null); $('world').focus({ preventScroll: true }); };
  listen.onclick = () => { if (item && 'f' in item) openAt(item.f); };
  edit.onclick = () => { const m = item; choose(null); if (m?.layer === 'markers') change(m); };
  next.onclick = () => choose(beside[(beside.findIndex((m) => m === item) + 1) % beside.length] ?? null);
  Object.assign(page, { target: '_blank', rel: 'noopener noreferrer' });
  head.append(name, shut);
  card.append(head, kind, words, moves, far, listen, page, next, edit);
  bar.id = 'mapbar';
  bar.setAttribute('role', 'group');
  bar.setAttribute('aria-label', 'Map');
  list.id = 'layers';
  list.hidden = true;
  const layers = text('button', 'Show'), button = (words: string, name: string, act: () => void) => { const b = text('button', words); b.setAttribute('aria-label', name); b.title = name; b.onclick = act; return b; };
  layers.title = 'Choose what the map shows';
  layers.setAttribute('aria-expanded', 'false');
  layers.setAttribute('aria-controls', 'layers');
  open = (on) => { list.hidden = !on; layers.setAttribute('aria-expanded', on); if (on) { drawLayers(); fitLayers(); } };
  layers.onclick = () => open(!!list.hidden);
  addEventListener('pointerdown', (e) => { if (!(e.target instanceof Node && bar.contains(e.target))) open(false); }, true);
  addEventListener('keydown', (e) => { if (e.key !== 'Escape') return; const inside = [card, receiverCard].some((c) => c.contains(document.activeElement)); open(false); choose(null); if (inside) $('world').focus({ preventScroll: true }); });
  bar.append(list, layers, button('Globe', 'The whole globe, turned to this station', whole), button('−', 'Zoom out', () => zoom(.5)), button('+', 'Zoom in', () => zoom(2)));
  ranges.append(...RANGES.map((back) => { const b = text('button', back[0]); b.title = `Who was heard ${back[2]}`; b.onclick = () => { chosenByHand = true; look(back); }; return b; }));
  ranges.setAttribute('role', 'group');
  ranges.setAttribute('aria-label', 'How far back');
  line.onclick = () => { if (farthest) fly(farthest); };
  days.id = 'daybar';
  line.id = 'dayline';
  const back = el('div', 'back');
  back.append(ranges, playButton);
  const [about, sources] = setupReceivers({ choose, fly: goTo, redraw });
  days.append(line, sources, back);
  $('globe').append(card, about, near, days, bar);
  const letGo = () => { if (item && isPast(item)) choose(null); };
  setupPlay({ over: days, globe: $('globe'), again: redraw, began: () => { choose(null); lookBack(); began(); }, resumed: letGo, ended: letGo });
  look(range);
}
/** A phone held sideways has no room for all of them, so there they scroll. */
function fitLayers(): void {
  const all = $('globe').getBoundingClientRect(), at = bar.getBoundingClientRect(), low = Math.min(all.bottom, $('dock').getBoundingClientRect().top);
  list.style.maxHeight = `${Math.max(at.top - all.top, low - at.bottom) - 12}px`;
}
function drawLayers(): void {
  const marked = allMarkers().length, owner = isOwner(), only = text('button', `Only those on ${station.band?.name ?? 'this band'} now`, 'only');
  only.title = 'Leaves out each OpenWebRX that may be on another band. Nobody says which one it is on.';
  only.hidden = !hasElsewhere() || !shown('receivers');
  only.setAttribute('aria-pressed', isOnlyNow());
  only.onclick = () => { showOnlyNow(!isOnlyNow()); only.setAttribute('aria-pressed', isOnlyNow()); };
  const all = keysOf(LAYERS).filter((id) => id === 'markers' ? marked : id !== 'receivers' || hasElsewhere()).map((id) => {
    const { name, color } = LAYERS[id], b = text('button', name), dot = el('i'), n = id === 'station' ? 0 : id === 'markers' ? marked : id === 'grid' ? heardSquares().length : id === 'receivers' ? shown(id) && countPlaces() : count(id);
    if (id === 'receivers') dot.className = 'ring';
    dot.style.background = color;
    b.prepend(dot);
    if (n) b.append(text('small', id === 'grid' ? `${n} today` : n.toLocaleString('en')));
    if (id === 'station' && !place.grid) { b.disabled = true; b.title = 'The owner has not said where it is'; }
    if (id === 'grid') b.title = 'What amateurs tell their place with. Those somebody was heard from today have a tint.';
    b.setAttribute('aria-pressed', shown(id));
    b.onclick = () => {
      if (id === 'receivers') { showReceivers(!shown(id)); only.hidden = !shown(id); return b.setAttribute('aria-pressed', shown(id)); }
      show(id, !shown(id)); if (item && !shown(item.layer)) choose(null); b.setAttribute('aria-pressed', shown(id)); save(); changed();
    };
    return id === 'receivers' ? [b, only] : b;
  }).flat();
  if (owner) { const b = text('button', marked ? 'Change markers' : 'Add markers', 'own'); b.onclick = () => { open(false); manage(); }; all.push(b); }
  list.replaceChildren(...all);
}

function longAgo(ms: number): string {
  const s = ms / 1000;
  return s < 5 ? 'Just now' : s < 90 ? `${Math.round(s)} s ago` : s < 5400 ? `${Math.round(s / 60)} min ago` : `${Math.round(s / 3600)} hours ago`;
}
/** The station's place is known to about 100 km, so nothing here sounds more exact than that. */
export function howFar(km: number): string {
  const about = km < 1000 ? Math.round(km / 10) * 10 : Math.round(km / 100) * 100;
  return `about ${about.toLocaleString('en')} km`;
}
/** Like "about 1,200 km northwest", or nothing when it can't be known. */
export function whereFrom(p: LatLon | null | undefined): string {
  if (!place.grid || !p) return '';
  const km = kilometers(place, p);
  return km < 80 ? 'near this station' : `${howFar(km)} ${direction(bearing(place, p))}`;
}
function fromHere(i: LatLon): string {
  const words = whereFrom(i);
  return words && words.charAt(0).toUpperCase() + words.slice(1) + (words.startsWith('near') ? '' : ' of this station');
}
function movement(i: Item | Marker | Past): string {
  if (i.layer === 'markers' || isPast(i)) return '';
  const height = i.altitude != null && Number.isFinite(i.altitude) ? `${i.altitude.toLocaleString('en')} ft high` : '', way = i.heading == null ? '' : `going ${direction(i.heading)}`;
  const both = [height, way].filter(Boolean).join(', ');
  return both && both.charAt(0).toUpperCase() + both.slice(1);
}

/** How long ago, or at what time while the day is played, and on which band if it isn't this one. */
function when(i: Item | Past): string {
  if (isPast(i)) return `at ${clockTime(i.at)} on ${i.band}`;
  const ago = longAgo(age(i));
  return `${ago.charAt(0).toLowerCase()}${ago.slice(1)}${i.band && i.band !== station.band?.name ? ` on ${i.band}` : ''}`;
}
/** Say at once what the pointer is on. `i` is null when it's on nothing, and `told` has other words for it: what it is, and more. */
export function hint(i: Chosen | null, x: number | undefined = 0, y: number | undefined = 0, W: number, told?: [title: string, words: string]): void {
  near.hidden = !i || i === item;
  if (!i || near.hidden) return;
  const [title, words] = told ?? [i.name, [i.layer === 'markers' ? KINDS[i.kind] : '', whereFrom(i), i.layer === 'markers' || i.layer === 'receivers' ? '' : when(i)].filter(Boolean).join(', ')];
  if (nearName.textContent !== title) nearName.textContent = title;
  if (nearWords.textContent !== words) nearWords.textContent = words;
  const w = near.offsetWidth;
  near.style.transform = `translate(${Math.round(x + 12 + w < W - 8 ? x + 12 : Math.max(8, x - 12 - w))}px,${Math.round(y - near.offsetHeight / 2)}px)`;
}

export function choose(i: Chosen | null): void {
  const receiver = i?.layer === 'receivers';
  item = i;
  drawn = '';
  openCard(i?.layer === 'receivers' ? i : null);
  card.hidden = !i || receiver;
  beside = i?.layer === 'markers' ? together(i) : [];
  if (i && !receiver) {
    fill();
    // Said once. The card itself changes every second, which nobody wants to hear.
    say([name, kind, words, moves, far].filter((e) => !e.hidden).map((e) => e.textContent).join('. '));
  }
  changed();
}
/** Only words change, so a button is never replaced under a finger. */
function fill(): void {
  const i = item, { band } = station;
  if (!i || i.layer === 'receivers') return;
  const mark = i.layer === 'markers', past = isPast(i), at = mark || past ? null : i, link = mark ? i.link : '';
  const now: [HTMLElement, string][] = [[name, i.name], [kind, mark ? KINDS[i.kind] : `${LAYERS[i.layer].one}, ${when(i)}`], [words, past || i.text === i.name ? '' : i.text], [moves, movement(i)], [far, fromHere(i)]];
  const state = now.map(([, t]) => t).join('\n');
  if (state !== drawn) for (const [e, t] of now) { if (e.textContent !== t) e.textContent = t; e.hidden = !t; }
  drawn = state;
  page.hidden = !link;
  if (link && page.title !== link) Object.assign(page, { href: link, title: link });
  next.hidden = beside.length < 2;
  if (!next.hidden) next.textContent = `Next of ${beside.length} here`;
  edit.hidden = !mark || !isOwner();
  listen.hidden = !at || !(audible(at) && band && at.f >= band.lo && at.f <= band.hi);
  if (at) listen.title = `Listen on ${mhz(at.f)} MHz`;
}
/** Keep the card beside its thing, `edge` pixels away from the top and the bottom. `flies` says that the map is on its way there. */
export function placeCard(spots: Pick<Spot<unknown>, 'x' | 'y' | 'item'>[], W: number, H: number, edge: number, left = 0, flies = false): void {
  if (!item) return;
  const receiver = item.layer === 'receivers', box = receiver ? receiverCard : card;
  if (!(item.layer === 'receivers' ? isPlace(item) : item.layer === 'markers' ? isMarked(item) : isPast(item) ? isPlaying() : isHere(item))) return choose(null);
  if (receiver) fillCard(); else fill();
  const at = spots.find((s) => s.item === item), w = box.offsetWidth, h = box.offsetHeight;
  // What is hidden loses the keyboard, so on the way it is only not to be seen.
  receiverCard.classList.toggle('flies', receiver && !at && flies);
  if (!at) { box.style.visibility = receiver && flies ? '' : 'hidden'; if (receiver) cardIsAt(null); return; }
  const least = left + 8, y = clamp(at.y - h / 2, edge, Math.max(edge, H - h - edge));
  const within = (right: number) => clamp(at.x + 22 + w < right ? at.x + 22 : at.x - 22 - w, least, Math.max(least, right - w));
  // The map's buttons lie over the card, so it stays beside them where it would reach under them.
  let x = within(W - 8);
  if (x + w > bar.offsetLeft && y + h > bar.offsetTop && y < bar.offsetTop + bar.offsetHeight && bar.offsetLeft - w > least) x = within(bar.offsetLeft - 8);
  box.style.visibility = '';
  box.style.transform = `translate(${Math.round(x)}px,${Math.round(y)}px)`;
  if (receiver) cardIsAt(at);
}
