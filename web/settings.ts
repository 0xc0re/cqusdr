// The settings: one window for everybody, with a list of pages on the left. On phones the list comes first
// and one page after it. What a page shows is in a module of its own; here is what holds them together.
import { balloonsPage, bandPage, finePage, recordersPage } from './band-pages.js';
import { linksPage, mqttPage, outsidePage, programsPage } from './connections.js';
import { decodePage, decodeRadioPage, decoderName, explain } from './decode-page.js';
import { openGallery } from './gallery.js';
import { clearPage, keptPage, loadKept } from './kept-page.js';
import { lookAtLinks } from './link-out.js';
import { forgetListeners, listenersPage, loadListeners, nowPage, visitors } from './listeners.js';
import { lookPage } from './look-page.js';
import { forgetNets, netAt, netPage, netsPage, newNetPage } from './nets.js';
import { notifyPage } from './notify.js';
import { PAGE_EVERY, changesPage, checkPage, loadChanges, loadOverview, needsNow, overviewPage } from './overview.js';
import { deedsPage, doorPage, forgetKey, forgetPeople, loadDeeds, loadDoor, loadPeople, peopleNow, peoplePage, personPage, stayPage } from './people.js';
import { finderPage, forgetFinder, programPage } from './radio-finder.js';
import { addRadio, bandsPage, forgetImport, newBandPage, radioPage, radiosPage } from './radio-pages.js';
import { elsewherePage } from './elsewhere-page.js';
import { loadPlaces } from './elsewhere.js';
import { allRadios, bandOf, haveRadios, loadRadios, radioOf, radioWith, runs, needsFirst } from './radio-store.js';
import { restPage } from './rest-page.js';
import { helpButton } from './ask-help.js';
import { endHold } from './hold.js';
import { offWayBack, onWayBack } from './way-back.js';
import { ALSO, ICONS, matcher } from './settings-words.js';
import { connectShell, isTyped, note, sendTyped, way, whileDrawing, whileSearching } from './settings-kit.js';
import { soundPage } from './sound-page.js';
import { filesPage, forgetOffer, stationPage } from './station-page.js';
import { aboutFile, loadOptions, loadStation, options } from './station-store.js';
import { isHelper, isOwner, mayDo, station } from './state.js';
import { forgetNotes, themesPage } from './theme-settings.js';
import { refreshThemes } from './themes.js';
import { $, el, keysOf, small, text } from './util.js';
import type { Held } from './hold.js';
import type { Lasting } from './protocol-types.js';
import type { Field } from './settings-kit.js';

const SOON = 5000; // milliseconds between looks at what changes by itself
/** What a page is about: the id of a radio or a band, or the number of a net or a person. */
type Arg = string | number | undefined;
export type PageId = 'overview' | 'check' | 'changes' | 'station' | 'files' | 'listeners' | 'now' | 'nets' | 'net' | 'new-net' | 'people' | 'deeds' | 'person' | 'stay' | 'door' | 'radios' | 'radio' | 'program' | 'rest'
  | 'bands' | 'new-band' | 'find-radios' | 'band' | 'fine' | 'recorders' | 'balloons' | 'decode' | 'decode-radio' | 'links' | 'elsewhere' | 'programs' | 'mqtt' | 'outside' | 'kept' | 'clear' | 'look' | 'themes' | 'sound' | 'notify';
type Page = {
  up?: PageId, keeps?: true, needs?: string, load?: () => unknown, every?: number, search?: false, about?: () => string[],
  /** Whether it is for the owner, with all below it, and whether helpers may see it, too. `forOwner` is only about itself. */
  owner?: true, helper?: true, forOwner?: true,
  /** It shows what radios.json says, or is there without the list beside it. */
  radios?: true, aside?: true,
  /** What it is called, or what says so. */
  name: string | Named['name'],
  /** Its rows, or nothing if what it is about is gone. */
  make: Named['make'],
};
/** Each takes the kind of `Arg` it is opened with. Written as methods, as TypeScript then lets it say only that one: whoever opens a page gives the right kind. */
interface Named { name(arg: Arg): string, make(arg: Arg): HTMLElement[] | null | undefined }
/** A page that is open, and how it was left when one below it was opened. */
type Open = { page: PageId, arg?: Arg, scroll?: number | undefined, focus?: Key | null };
const named = (of: (id: string) => { name: string } | undefined) => (id: string) => of(id)?.name ?? '';
/** Every page. `up` is the one above it, which has the same `arg` where `keeps` says so, `needs` a feature the station has to have, and `every` how often to
 *  `load` again. Where a page is about one of several, `about` names those whose rows a search looks at. */
const PAGES: Record<PageId, Page> = {
  overview: { name: 'Overview', owner: true, load: loadOverview, every: PAGE_EVERY, search: false, make: () => { const about = aboutFile(); return overviewPage(solve, decoderName, openActivity, about ? [note(...about)] : []); } },
  check: { name: 'Check this station', up: 'overview', search: false, make: checkPage },
  changes: { name: 'What is new', up: 'overview', load: loadChanges, search: false, make: changesPage },
  station: { name: 'Station', owner: true, load: loadStation, make: stationPage },
  files: { name: 'Bookmarks for everyone', up: 'station', make: filesPage },
  listeners: { name: 'Listeners', owner: true, helper: true, load: loadListeners, every: SOON, make: listenersPage },
  now: { name: 'Listening now', up: 'listeners', load: loadListeners, every: SOON, search: false, make: nowPage },
  nets: { name: 'Captions and nets', up: 'listeners', load: loadOptions, make: netsPage },
  net: { name: (i: number) => netAt(i)?.name ?? 'Net', up: 'nets', load: loadOptions, make: netPage, about: () => [] },
  'new-net': { name: 'Add a net', up: 'nets', search: false, make: newNetPage },
  people: { name: 'Owners and helpers', up: 'listeners', load: () => Promise.all([loadPeople(), loadDeeds()]), make: peoplePage },
  deeds: { name: 'What helpers did', up: 'people', load: loadDeeds, search: false, make: deedsPage },
  person: { name: (id: number) => peopleNow()?.find((p) => p.id === id)?.name ?? '', up: 'people', load: loadPeople, make: personPage, about: () => [] },
  stay: { name: 'How long visitors stay', up: 'listeners', load: loadDoor, make: stayPage },
  door: { name: 'Robots and countries', up: 'listeners', load: loadDoor, make: doorPage },
  radios: { name: 'Radios and bands', owner: true, radios: true, make: radiosPage },
  radio: { name: named(radioOf), up: 'radios', radios: true, make: radioPage, about: () => inUse().map((r) => r.id) },
  program: { name: 'Its program', up: 'radio', keeps: true, radios: true, make: programPage, about: () => inUse().map((r) => r.id) },
  rest: { name: 'When nobody listens', up: 'radios', radios: true, make: restPage, about: () => inUse().map((r) => r.id) },
  bands: { name: (id: string) => `Bands of ${radioOf(id)?.name ?? ''}`, up: 'radios', radios: true, make: bandsPage, about: () => allRadios().filter((r) => !r.on).map((r) => r.id) },
  'new-band': { name: 'Add a band', up: 'radios', radios: true, search: false, make: newBandPage },
  'find-radios': { name: 'Find radios', up: 'radios', radios: true, search: false, make: () => finderPage(addRadio) },
  band: { name: named(bandOf), up: 'radios', radios: true, make: bandPage, about: () => bandsNow() },
  fine: { name: 'Sample rate, center and gain', up: 'band', keeps: true, radios: true, make: finePage, about: () => bandsNow() },
  recorders: { name: 'Record what is said', up: 'band', keeps: true, radios: true, make: recordersPage, about: () => bandsNow() },
  balloons: { name: 'Weather balloons', up: 'band', keeps: true, radios: true, make: balloonsPage, about: () => bandsNow() },
  decode: { name: 'Always decode', owner: true, radios: true, load: () => Promise.all([loadRadios(), loadOverview()]), every: PAGE_EVERY, make: decodePage },
  'decode-radio': { name: 'Always decode', up: 'decode', radios: true, search: false, make: decodeRadioPage },
  links: { name: 'Connections', owner: true, load: () => Promise.all([loadStation(), loadOptions(), lookAtLinks(), ...(may('elsewhere') ? [loadPlaces()] : [])]), every: PAGE_EVERY, make: linksPage },
  elsewhere: { name: 'Listen from elsewhere', up: 'links', needs: 'elsewhere', search: false, load: loadPlaces, make: elsewherePage },
  programs: { name: 'Other programs', up: 'links', load: lookAtLinks, every: PAGE_EVERY, make: programsPage },
  mqtt: { name: 'Home automation', up: 'links', load: loadStation, every: PAGE_EVERY, make: mqttPage },
  outside: { name: 'Address and proxy', up: 'links', load: loadOptions, make: outsidePage },
  kept: { name: 'What is kept', owner: true, load: loadKept, every: PAGE_EVERY, make: keptPage },
  clear: { name: 'Clear now', up: 'kept', load: loadKept, every: PAGE_EVERY, make: clearPage },
  look: { name: 'Look', aside: true, load: () => refreshThemes().then(draw), make: lookPage },
  themes: { name: 'Themes for everyone', up: 'look', forOwner: true, make: themesPage },
  sound: { name: 'Sound and captions', make: soundPage },
  notify: { name: 'Notifications', make: notifyPage },
};
for (const p of Object.values(PAGES)) if (p.radios) { p.load ??= loadRadios; p.every ??= SOON; }
// Another device may change any of them.
for (const p of Object.values(PAGES)) if (p.load && !p.aside) p.every ??= PAGE_EVERY;
const inUse = () => allRadios().filter((r) => r.on);
/** The band the first radio is on, which stands for all others in a search. */
const bandsNow = () => inUse().slice(0, 1).map((r) => runs(r)?.band ?? r.bands[0]?.id ?? '').filter(bandOf);
const top = (id: PageId) => { for (let up: PageId | undefined; (up = PAGES[id].up);) id = up; return id; };
const may = (id: PageId): boolean => {
  const { owner, helper } = PAGES[top(id)], { needs } = PAGES[id];
  if (needs && !station.features.has(needs)) return false;
  return !owner && !PAGES[id].forOwner || isOwner() || !!helper && id === 'listeners' && mayDo('listeners');
};
/** The same for a name that comes from a text. */
export const mayOpen = (page: string): page is PageId => isPage(page) && may(page);
const isPage = (page: string): page is PageId => Object.hasOwn(PAGES, page);
const titleOf = ({ page, arg }: Pick<Open, 'page' | 'arg'>) => { const { name } = PAGES[page]; return typeof name === 'function' ? name(arg) : name; };

const box = $('set');
/** What the rest of the page does for the settings. */
export type Hooks = { demo: boolean, signIn: () => void, signOut: () => unknown, asVisitor: () => void, openActivity: () => void };
let hooks: Hooks = { demo: false, signIn() {}, signOut() {}, asVisitor() {}, openActivity() {} }, path: Open[] = [], asked = '', before: HTMLElement | null = null, timer = 0, shown = '', drawn = ''; // the page whose top was shown last, and the one that is drawn
/** What the rest of the page does for this one: `signIn`, `signOut`, `asVisitor` and `openActivity`, and whether it is the `demo`. */
export function setupSettings(more: Hooks): void { hooks = more; }
const openActivity = () => { shut(); hooks.openActivity(); };
connectShell({ draw, open: deeper, back });

// ---------- opening, going and closing ----------
/** On a page, `true` for the radio that is on, or on the first one there is. */
export async function openSettings(page?: string | true | null, arg?: Arg): Promise<void> {
  endHold('settings', 'door'); // that can be opened without going in
  if (!box.hidden) leave();
  if (page === true) {
    if (isOwner()) await loadRadios();
    const [r] = [...inUse().filter((q) => runs(q)?.band === station.band?.id), ...inUse()];
    const leads = r && !needsFirst(); // the page of an example is no help
    page = leads ? 'radio' : 'radios';
    arg = leads ? r.id : undefined;
  }
  const first = typeof page === 'string' && mayOpen(page) ? page : small.matches ? null : isOwner() ? 'overview' : may('listeners') ? 'listeners' : 'look';
  if (!before && document.activeElement instanceof HTMLElement) before = document.activeElement;
  path = first ? wayTo(first, arg) : [];
  asked = '';
  shown = '';
  const find = box.querySelector<HTMLInputElement>('.find');
  if (find) find.value = '';
  box.hidden = false;
  cover();
  push();
  loadAll();
  arrive();
  (small.matches ? box.querySelector(first ? 'h3' : 'h2') : box.querySelector<HTMLElement>('[aria-current]') ?? box.querySelector('h3'))?.focus({ preventScroll: true, focusVisible: false });
}
let empty = false; // whether all that the pages show went, as somebody else could be reading
function loadAll(): void {
  if (!isOwner()) return;
  empty = false;
  for (const load of [loadRadios, loadStation, loadOptions, loadPeople, loadDoor, loadKept, loadListeners, loadOverview, lookAtLinks]) load();
}
function wayTo(page: PageId, arg?: Arg): Open[] {
  const { up, keeps } = PAGES[page];
  return [...(up ? wayTo(up, keeps ? arg : undefined) : []), { page, arg }];
}
const here = () => path.at(-1);
/** After any change of place: load what the page shows, and go on doing so. */
function arrive(): void {
  clearInterval(timer);
  const at = here(), page = at && PAGES[at.page];
  page?.load?.();
  if (page?.every) timer = setInterval(() => { if (!document.hidden) page.load?.(); }, page.every);
  draw();
}
/** What was typed counts, and what was only shown once is gone. */
function leave(): void {
  sendTyped(box);
  const at = here();
  if (at) { at.scroll = box.querySelector('main')?.scrollTop; at.focus = keyOf(document.activeElement); }
  forgetKey(); forgetImport(); forgetOffer(); forgetNotes();
}
function deeper(page: string, arg?: string | number): void {
  if (!isPage(page)) throw new Error(`The settings have no page “${page}”`);
  leave();
  if (asked || !here()) { path = wayTo(page, arg); clearSearch(); } else path.push({ page, arg });
  explain(null, '');
  arrive();
  box.querySelector('h3')?.focus({ preventScroll: true, focusVisible: false });
}
function go(page: PageId): void { leave(); path = [{ page }]; clearSearch(); explain(null, ''); arrive(); if (small.matches) box.querySelector('h3')?.focus({ preventScroll: true, focusVisible: false }); }
function back(): void {
  leave();
  if (asked) clearSearch(); else path.pop();
  arrive();
  const at = here(), main = box.querySelector('main');
  if (at?.scroll && main) main.scrollTop = at.scroll;
  (byKey(at?.focus) ?? box.querySelector(here() ? 'h3' : 'h2'))?.focus({ preventScroll: true, focusVisible: false });
}
function clearSearch(): void { asked = ''; const find = box.querySelector<HTMLInputElement>('.find'); if (find) find.value = ''; }
export function shut(): void {
  if (box.hidden) return;
  leave();
  clearInterval(timer);
  box.hidden = true;
  forget();
  cover();
  offWayBack('settings');
  const to = before?.isConnected && before.checkVisibility?.() ? before : $('more').querySelector('summary');
  before = null;
  to?.focus({ preventScroll: true, focusVisible: false });
}
function forget(): void { path = []; forgetListeners(); box.replaceChildren(); }
/** For forget.ts, which empties what the server keeps. The rest of what the pages know goes here, and while Help has their
 *  place also the hidden page itself. */
export function forgetPrivate(): void {
  for (const go of [forgetListeners, forgetPeople, forgetKey, forgetImport, forgetOffer, forgetNotes, forgetNets, forgetFinder]) go();
  explain(null, '');
  empty = true;
  if (!box.hidden) return draw();
  box.replaceChildren();
  asked = shown = '';
}
/** Help takes their place. All stays as it is, also what is typed, unless somebody else could be reading meanwhile. */
export function setAside(): Held {
  const parts = ['nav', 'main'].map((s) => box.querySelector(s)), far = parts.map((e) => e?.scrollTop);
  clearInterval(timer);
  box.hidden = true;
  cover();
  offWayBack('settings');
  return {
    of: box,
    back: () => {
      box.hidden = false;
      cover();
      push();
      const anew = !box.firstChild;
      if (empty) loadAll();
      arrive();
      if (anew) box.querySelector(here() ? 'h3' : 'h2')?.focus({ preventScroll: true, focusVisible: false });
      else parts.forEach((e, i) => { if (e) e.scrollTop = far[i] ?? 0; });
    },
    end: () => { leave(); forget(); before = null; },
  };
}
/** The page that is shown and those above it, nearest first. */
export function places(): string[] {
  const out: string[] = [];
  for (let id: PageId | null | undefined = asked ? null : here()?.page; id; id = PAGES[id].up) out.push(`settings:${id}`);
  return out;
}
/** One step out: of the search, of a page below another, of the settings. */
export function escape(): void { if (asked) { clearSearch(); draw(); } else if (path.length > 1) back(); else shut(); }
box.addEventListener('keydown', (e) => { if (e.key === 'Escape') { e.stopPropagation(); escape(); } });
/** On a phone nothing behind it can be reached. Elsewhere it is a window beside others. It isn't called modal, as
 *  screen readers would then leave out the message with Undo. */
function cover(): void {
  const all = !box.hidden && small.matches;
  for (const s of ['.bar', '#desk', '#time', '#capt']) document.querySelector<HTMLElement>(s)!.inert = all; // index.html has them
}
function push(): void {
  if (small.matches) onWayBack('settings', () => { if (asked || path.length) { push(); back(); } else shut(); });
}
small.addEventListener('change', () => { if (box.hidden) return; cover(); if (!small.matches && !path.length) openSettings(); else { shown = ''; draw(); } });

/** Where something that needs the owner is put right. */
function solve(what: string, need: Lasting): void {
  if (what === 'gallery') { shut(); return openGallery(); }
  if (what === 'report') return deeper('links');
  if (what === 'disk') return deeper('kept');
  if (what === 'proxy') return deeper('outside');
  if (need.kind === 'radio') return deeper('radio', need.radio);
  if (need.kind === 'busy') return bandOf(need.band) ? deeper('fine', need.band) : deeper('radio', need.radio);
  deeper('decode');
  if (need.kind !== 'program') return;
  const band = radioWith(need.band) && bandOf(need.band);
  explain(need.band, need.decoders.find((id) => band?.background.some(([d]) => d === id)) ?? need.decoders[0] ?? '');
  draw();
  box.querySelector('.steps')?.scrollIntoView({ block: 'center' });
}

// ---------- drawing ----------
const CONTROLS = 'button,input,select,h2,h3';
/** What a control is called, to find the one that takes its place after drawing. */
const nameOf = (e: HTMLElement) => `${e.closest('nav') ? 'nav' : ''} ${e.closest<HTMLElement>('[data-name]')?.dataset.name ?? ''} ${e.getAttribute('aria-label') ?? e.dataset.name ?? e.textContent}`;
/** Its name, and which of those with that name it is. */
type Key = { name: string, nth: number };
function keyOf(e: Element | null): Key | null {
  if (!(e instanceof HTMLElement) || !box.contains(e) || !e.matches(CONTROLS)) return null;
  const name = nameOf(e);
  return { name, nth: [...box.querySelectorAll<HTMLElement>(CONTROLS)].filter((o) => nameOf(o) === name).indexOf(e) };
}
function byKey(key: Key | null | undefined): HTMLElement | null | undefined {
  if (!key) return null;
  const all = [...box.querySelectorAll<HTMLElement>(CONTROLS)].filter((o) => nameOf(o) === key.name);
  return all[key.nth] ?? all.at(-1);
}
const HANDLERS = ['onclick', 'onchange', 'oninput', 'onblur', 'onkeydown', 'ondblclick', 'send'] as const;
type Control = HTMLElement & Pick<Field, 'send'>;
const controls = (e: Control): Control[] => [e, ...e.querySelectorAll<Control>('button,input,select')];
function hand<K extends typeof HANDLERS[number]>(to: Control, from: Control, what: K): void { if (from[what]) to[what] = from[what]; }
/** What looks the same stays, with whatever is typed there, and does what the new one would do. */
function isKept(old: ChildNode, fresh: HTMLElement): boolean {
  if (old === fresh) return true;
  if (!(old instanceof HTMLElement) || !old.isEqualNode(fresh)) return false;
  // A form for something new belongs together with what is typed in it.
  if (old.querySelector('[data-draft]')) return true;
  const all = controls(fresh);
  controls(old).forEach((e, i) => {
    const from = all[i];
    if (from) for (const h of HANDLERS) hand(e, from, h);
    const usual = e instanceof HTMLSelectElement ? [...e.options].findIndex((o) => o.defaultSelected) : -1;
    if (e instanceof HTMLSelectElement && usual > -1 && e.selectedIndex !== usual) e.selectedIndex = usual;
  });
  return true;
}
function patch(parent: HTMLElement, fresh: HTMLElement[]): void {
  const old = [...parent.childNodes];
  let first = 0, last = 0;
  // Neither goes past the end of the shorter one, so there is always something at each place.
  while (first < Math.min(old.length, fresh.length) && isKept(old[first]!, fresh[first]!)) first++;
  while (last < Math.min(old.length, fresh.length) - first && isKept(old.at(-1 - last)!, fresh.at(-1 - last)!)) last++;
  const out = old.slice(first, old.length - last), come = fresh.slice(first, fresh.length - last);
  if (out.length === come.length) return come.forEach((e, i) => { const was = out[i]; if (was && !isKept(was, e)) was.replaceWith(e); });
  for (const e of out) e.remove();
  const after = old[old.length - last] ?? null;
  for (const e of come) parent.insertBefore(e, after);
}

function draw(): void {
  if (box.hidden) return;
  let page: Page | null = null, rows: HTMLElement[] | null | undefined = null;
  for (let last: Open | undefined; !asked && (last = here());) {
    page = PAGES[last.page];
    rows = !may(last.page) ? null : page.radios && !haveRadios() ? [text('p', 'One moment…', 'why')] : page.make(last.arg);
    if (rows) break;
    path.pop(); // it is gone: removed elsewhere, or for somebody else now
    if (!path.length) clearInterval(timer); // and isn't asked for any more
  }
  if (!rows && !asked && !small.matches) { path = [{ page: may('overview') ? 'overview' : 'look' }]; return arrive(); }
  if (!box.firstChild) box.append(el('nav'), el('main'));
  const nav = box.querySelector('nav')!, main = box.querySelector('main')!, /* made just now, or before */ at = document.activeElement, focus = keyOf(at);
  const place = asked ? `find ${asked}` : path.map(({ page: p, arg }) => `${p} ${arg ?? ''}`).join('/');
  // What is typed on one page is nothing to another, whatever its fields are called.
  const moved = place !== drawn, typed = moved ? [] : [...main.querySelectorAll('input')].filter(isTyped).map((i) => ({ i, key: keyOf(i), value: i.value }));
  drawn = place;
  whileDrawing(() => {
    patch(nav, list());
    const all = [header(), ...(asked ? found() : rows ?? [])];
    if (moved) main.replaceChildren(...all); else patch(main, all);
    box.classList.toggle('aside', !!page?.aside && !asked);
    box.classList.toggle('one', !!rows || !!asked);
    box.classList.toggle('asks', !!asked);
    if (place !== shown) main.scrollTop = 0;
    shown = place;
  });
  for (const { i, key, value } of typed) {
    const now = i.isConnected ? null : byKey(key);
    if (now instanceof HTMLInputElement && !isTyped(now)) now.value = value;
  }
  if (focus && !at?.isConnected && document.activeElement !== at) byKey(focus)?.focus({ preventScroll: true });
}
const icon = (id: string) => { const e = el('i', 'icon', `<svg class="i" viewBox="0 0 20 20" aria-hidden="true">${ICONS[id]}</svg>`); return e; };
function item(id: string, name: string, press: () => void, more?: string): HTMLButtonElement {
  const b = el('button');
  b.append(icon(id), text('span', name), ...(more ? [text('small', more)] : []));
  b.dataset.name = name;
  b.onclick = press;
  return b;
}
function list(): HTMLElement[] {
  const find = box.querySelector<HTMLInputElement>('.find') ?? finder(), title = el('div', 'phonenav'), all = keysOf(PAGES).filter((id) => !PAGES[id].up && may(id));
  const heading = text('h2', 'Settings');
  heading.tabIndex = -1;
  title.append(heading, cross());
  const button = (id: PageId) => {
    const many = id === 'listeners' && visitors(), b = item(id, titleOf({ page: id }), () => go(id), many ? many.toLocaleString() : '');
    if (path[0]?.page === id && !asked) b.setAttribute('aria-current', 'page');
    if (id === 'overview') b.toggleAttribute('data-needs', needsNow() > 0);
    return b;
  };
  const ours = all.filter((id) => PAGES[id].owner), mine = all.filter((id) => !PAGES[id].owner), end = el('div', 'last');
  if (!hooks.demo) {
    if (station.role === 'owner') end.append(item('eye', isOwner() ? 'See it as a visitor' : 'Back to the owner view', () => hooks.asVisitor()));
    const me = signing();
    if (me) end.append(item('out', me.name, me.go));
  }
  return [title, find, ...(ours.length ? [text('h2', 'This station'), ...ours.map(button)] : []), text('h2', 'Only for you, on this device'), ...mine.map(button), end];
}
function signing(): { name: string, go: () => void } | null {
  if (hooks.demo) return null;
  return station.role === 'owner' || isHelper() ? { name: 'Sign out', go: () => hooks.signOut() } : { name: 'Sign in', go: () => { shut(); hooks.signIn(); } };
}
function finder(): HTMLInputElement {
  const i = el('input', 'find');
  Object.assign(i, { type: 'search', placeholder: 'Find a setting', autocomplete: 'off', spellcheck: false, maxLength: 60 });
  i.setAttribute('aria-label', 'Find a setting');
  i.oninput = () => { asked = i.value.trim().toLowerCase(); if (!asked && !path.length && !small.matches) path = [{ page: 'look' }]; draw(); };
  return i;
}
function cross(): HTMLButtonElement { const b = text('button', '×', 'x'); b.setAttribute('aria-label', 'Close'); b.onclick = shut; return b; }
function header(): HTMLElement {
  const e = el('header'), at = here(), h = text('h3', asked ? 'Found' : at ? titleOf(at) : '');
  h.tabIndex = -1;
  const above = asked ? undefined : path.at(-2);
  if (small.matches || above) {
    const b = el('button', 'back', '<svg class="i" viewBox="0 0 20 20" aria-hidden="true"><path d="M12 4l-6 6 6 6"/></svg>'), to = above ? titleOf(above) : 'Settings';
    // Where both don't fit, the title goes first and the arrow says enough.
    if ((h.textContent.length + to.length) * 12 < box.clientWidth - 140) b.append(text('span', to));
    b.setAttribute('aria-label', `Back to ${to}`);
    b.onclick = back;
    e.append(b);
  }
  e.append(h, ...places().length ? [helpButton(places(), h.textContent)] : [], cross());
  return e;
}

// ---------- finding a setting ----------
/** The rows themselves, wherever they live, so that they work right here. What is called that goes before what only tells of it. */
function found(): HTMLElement[] {
  const fits = matcher(asked), out: { far: boolean, all: HTMLElement[] }[] = [];
  const add = (heading: string, rows: HTMLElement[]) => {
    const near = rows.filter((e) => fits(`${e.dataset.name} ${ALSO[e.dataset.name ?? ''] ?? ''}`));
    if (rows.length) out.push({ far: !near.length, all: [text('h4', heading), ...near, ...rows.filter((e) => !near.includes(e))] });
  };
  whileSearching(() => {
    for (const id of keysOf(PAGES)) {
      if (!may(id)) continue;
      const page = PAGES[id], { name } = page;
      const isItself = typeof name === 'string' && id !== 'decode-radio' && fits(`${name} ${ALSO[name] ?? ''}`);
      const args = page.about ? page.about() : [undefined], ready = !page.radios || haveRadios();
      const rows = page.search === false || !ready ? [] : args.flatMap((arg) => (page.make(arg) ?? []).filter((e) => e.dataset.name && e.dataset.name !== name && fits(`${e.dataset.name} ${e.querySelector('small')?.textContent ?? ''} ${ALSO[e.dataset.name] ?? ''}`)));
      // A page that is shown by its rows, or that a row found before leads to, needs no way of its own.
      if (isItself && !rows.length && (!page.about || args.length) && !out.some(({ all }) => all.some((e) => e.dataset.name === name))) rows.push(way(name, page.up ? titleOf({ page: page.up, arg: args[0] }) : '', '', () => deeper(id, args[0])));
      add(args[0] === undefined ? typeof name === 'string' ? name : '' : page.keeps ? `${titleOf({ page: id })}, ${(bandOf(args[0]) ?? radioOf(args[0]))?.name}` : titleOf({ page: id, arg: args[0] }), rows);
    }
    const me = signing();
    if (me && fits(`${me.name} ${ALSO[me.name]}`)) out.unshift({ far: false, all: [text('h4', 'You'), way(me.name, '', '', me.go)] });
  });
  return out.length ? out.sort((a, b) => +a.far - +b.far).flatMap(({ all }) => all) : [text('p', 'No setting is called that.', 'none')];
}
/** Something changed that the settings may show: who is signed in, the band, or what another device saved. */
export function news(): void {
  // A helper's right to see who listens may have gone, also while Help has the place of the page.
  if (!may('listeners') && forgetListeners() && box.hidden) box.replaceChildren();
  if (box.hidden) return;
  if (isOwner()) { if (empty) loadAll(); loadRadios(); loadOptions(); loadStation(); const at = here(); if (at) PAGES[at.page].load?.(); }
  draw();
}
