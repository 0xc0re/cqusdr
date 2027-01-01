// Saved frequencies: the listener's own, kept in this browser, and those the owner keeps for everyone.
import { ask as askBand } from './bands.js';
import { readings } from './frequencies.js';
import { available, isMode, modeFor, reads } from './modes.js';
import { goTo, openMark, scansSome, setScan } from './receivers.js';
import { repeaterOffer } from './repeaters.js';
import { openSettings } from './open-settings.js';
import { signals, under, worth } from './signals.js';
import { isOwner, item, mayDo, onOtherTab, save, station, store, theBand } from './state.js';
import { openSide, shutSide, side } from './windows.js';
import { clamp, el, keysOf, mhz, svg, text, toast } from './util.js';
import type { ModeName } from './modes.js';
import type { Api, Bookmark, GuideProgram } from './protocol-types.js';
import type { Receiver } from './receivers.js';
import type { Signal } from './signals.js';
import type { Item, Kept, Mark } from './state.js';

/** One of the listener's own, whose name, frequency and mode were looked at. Folder and note weren't: see folderOf(). */
type Own = Item & { n: string, f: Khz, mode: ModeName, folder?: unknown, note?: unknown } & { [K in 'all' | 'guide' | 'km' | 'more']?: undefined };
/** One that the owner keeps for everyone. `km` is how far from the station it is sent. */
type Shared = { n: string, f: Khz, mode: ModeName, km?: number | undefined, folder?: string | undefined, note?: string | undefined, all: true } & { [K in 'guide' | 'more']?: undefined };
/** A station of the shortwave guide that is on now, and `more` about what it sends. */
type OnAir = { n: string, f: Khz, mode: ModeName, all: true, guide: true, more: string } & { [K in 'km' | 'folder' | 'note']?: undefined };
/** A row of the window. */
type Listed = Own | Shared | OnAir;
type Row = HTMLDivElement & { mark: Listed };
/** What is written in the fields of one. */
type Written = { n: string, folder: string, note: string };
/** Where to go. Without a mode the receiver keeps its own. */
type Goal = { f: Khz, mode?: ModeName | undefined };
/** Tells what was done, and takes what undoes it. */
type Say = (words: string, undo?: () => void) => void;

const win = side('marks', 'Bookmarks', 96, 330, 300, () => { shutSide(win); clearInterval(looking); offered = null; });
const ask = el('div', 'ask'), box = el('input'), list = el('div', 'hits'), foot = el('div', 'foot');
const tools = el('div', 'sorts'), folders = el('select'), order = el('select'), scan = text('button', 'Scan'), scans = text('p', '', 'scans');
const LONGEST = { n: 60, folder: 30, note: 200 }; // letters, as in bookmarks.rs
const MOST_USED = 200;
let folder = ''; // the one that is shown, or all of them
let guide: OnAir[] = [], guideFor = '', guideAt = 0; // shortwave stations on now
let stale = false; // something came while a name was typed
let offered: HTMLElement | null = null; // repeaters from a file, until they are added or not
let shared: Shared[] = [], looking = 0, waiting: Goal | null = null; // a bookmark on a band the radio is still going to
Object.assign(box, { placeholder: 'Find a name or frequency', autocomplete: 'off' });
box.setAttribute('aria-label', 'Find a bookmark');
box.oninput = draw;
ask.append(box);
folders.setAttribute('aria-label', 'Folder');
order.setAttribute('aria-label', 'Order');
order.append(...[['f', 'Frequency'], ['n', 'Name'], ['used', 'Lately used']].map(([value, words]) => new Option(words, value)));
folders.onchange = () => { folder = folders.value; draw(); };
order.onchange = () => { store.markOrder = order.value; save(); draw(); };
scan.onclick = toggleScan;
tools.append(folders, order, scan);
win.body.append(ask, tools, scans, list, foot);

const here = (f: Khz): boolean => f >= theBand().lo && f <= theBand().hi;
// `guide` entries come and go by themselves, so they can't be changed. What is in a mode that this page doesn't know is left out.
const read = (all: Bookmark[]): Shared[] => all.flatMap(({ name, freq_hz, mode, km, folder, note }): Shared[] => isMode(mode) ? [{ n: name, f: freq_hz / 1000, mode, km, folder, note, all: true }] : []);
// What this browser kept may be older, or damaged.
const short = (words: unknown, most: number): string => typeof words === 'string' ? [...words.replace(/\p{Cc}/gu, ' ').trim()].slice(0, most).join('').trim() : '';
const folderOf = (m: { folder?: unknown }): string => short(m.folder, LONGEST.folder), noteOf = (m: { note?: unknown }): string => short(m.note, LONGEST.note);
const write = (m: Own | Shared): Bookmark => ({ name: m.n, freq_hz: Math.round(m.f * 1000), mode: m.mode, ...(m.km != null && { km: m.km }), ...(folderOf(m) && { folder: folderOf(m) }), ...(noteOf(m) && { note: noteOf(m) }) });
const isMine = (m: Kept<Mark>): m is Own => typeof m.n === 'string' && typeof m.f === 'number' && Number.isFinite(m.f) && isMode(m.mode);
const mine = () => store.marks.filter(isMine);

/** Everything saved, by this listener and for everyone. */
export const allMarks = (): (Own | Shared)[] => [...mine(), ...shared];

export async function loadBookmarks(): Promise<void> {
  try {
    const reply = await fetch('/api/bookmarks');
    if (reply.ok) shared = read(await reply.json() as Bookmark[]); // the types are made from the server's own, here and below
  } catch { /* the page works without them */ }
  asked = true;
  drawUnlessNaming();
}
let asked = false;
/** Stations on this band now, from the owner's shortwave guide. */
async function loadGuide(): Promise<void> {
  const { id, lo, hi } = theBand();
  if (id === guideFor && Date.now() - guideAt < 60_000) return;
  guideFor = id;
  guideAt = Date.now();
  let on: OnAir[] = [];
  try {
    const reply = await fetch(`/api/guide?low=${lo * 1000}&high=${hi * 1000}`);
    if (reply.ok) on = (await reply.json() as GuideProgram[]).flatMap(({ name, freq_hz, mode, language, target }): OnAir[] => isMode(mode) ? [{ n: name, f: freq_hz / 1000, mode, all: true, guide: true, more: [language, target && `for ${target}`].filter(Boolean).join(', ') }] : []);
  } catch { /* the window works without it */ }
  if (guideFor !== id) return;
  guide = on;
  drawUnlessNaming();
}
/** Not while a name is being typed; it is drawn right after. */
function drawUnlessNaming(): void { if (list.querySelector('.mk input')) stale = true; else if (win.on) draw(); }
onOtherTab(drawUnlessNaming);
win.news = drawUnlessNaming;
/** Who may change those for everyone is another now. */
export { drawUnlessNaming as redrawBookmarks };
export function toggleBookmarks(): void {
  if (win.on) return win.close();
  openSide(win);
  draw();
  looking = setInterval(() => { light(); showScan(); loadGuide(); }, 1000);
  loadGuide();
  if (asked) loadBookmarks(); // somebody may have changed them
}

/** After a change of band: go on to the bookmark that asked for it. */
export function bookmarksHere(): void {
  if (waiting && here(waiting.f)) setTimeout(goToMark, 0, waiting);
  waiting = null;
  drawUnlessNaming();
}

/** Save what a receiver is on. */
export function keepThis(r: Pick<Receiver, 'f' | 'mode'>): void {
  const known = [...shared, ...mine()].find((m) => m.mode === r.mode && Math.abs(m.f - r.f) < .05);
  if (win.on) openSide(win); else toggleBookmarks();
  if (known) return toast(`${known.n} is saved already.`);
  const m = item({ n: under(r.f)?.name ?? `${mhz(r.f)} ${r.mode}`, f: r.f, mode: r.mode, ...(folder && { folder }) });
  store.marks.push(m);
  save();
  box.value = '';
  draw();
  edit(m);
}
/** Its name, folder and note, in place of its row. With `typed` it begins with that. */
function edit(m: Own | Shared, typed?: Written): void {
  const line = rowWith(m), form = el('form', 'ed'), known = el('datalist'), was = { n: m.n, folder: folderOf(m), note: noteOf(m) };
  if (!line) return;
  const field = (key: keyof Written, name: string): HTMLInputElement => {
    const input = el('input');
    Object.assign(input, { value: (typed ?? was)[key], maxLength: LONGEST[key], enterKeyHint: 'done', autocomplete: 'off' });
    if (key !== 'n') input.placeholder = name;
    input.setAttribute('aria-label', name);
    input.name = key;
    return input;
  };
  const name = field('n', 'Name'), place = field('folder', 'Folder'), about = field('note', 'Note'), typedIn = (key: keyof Written, { value }: HTMLInputElement) => short(value, LONGEST[key]);
  known.id = 'markfolders';
  known.append(...allFolders().map((name) => new Option(name)));
  place.setAttribute('list', known.id);
  let over = false;
  const done = (keep: boolean, byKey?: boolean) => {
    if (over) return;
    over = true;
    const now = { n: typedIn('n', name) || was.n, folder: typedIn('folder', place), note: typedIn('note', about) };
    now.folder = allFolders().find((name) => name.toLowerCase() === now.folder.toLowerCase()) ?? now.folder;
    if (keep && keysOf(was).some((key) => now[key] !== was[key])) {
      if (m.all) { editShared(m, now, line, byKey); return; }
      Object.assign(m, now);
      for (const key of ['folder', 'note'] as const) if (!m[key]) delete m[key];
      save();
    }
    const leave = () => { leaveForm(m, line); if (byKey) rowWith(m)?.querySelector<HTMLElement>('.rn')?.focus({ preventScroll: true }); };
    // Were it gone at once, what somebody presses below it would move away from under the hand.
    if (pressed) addEventListener('pointerup', () => setTimeout(leave), { once: true, capture: true }); else leave();
  };
  form.addEventListener('focusout', (e) => {
    // Another program or tab may have come up, and then the keyboard comes back here.
    if (!(e.relatedTarget instanceof Node && form.contains(e.relatedTarget)) && document.activeElement !== e.target) done(true);
  });
  form.addEventListener('pointerdown', (e) => { if (e.target === form) e.preventDefault(); });
  form.addEventListener('mousedown', (e) => { if (e.target === form) e.preventDefault(); });
  form.onsubmit = (e) => e.preventDefault();
  form.onkeydown = (e) => {
    if (e.isComposing || e.key !== 'Enter' && e.key !== 'Escape') return;
    e.preventDefault(); // or the button that gets the keyboard would be pressed by the same key
    e.stopPropagation();
    done(e.key === 'Enter', true);
  };
  form.append(name, place, about, known);
  line.replaceChildren(form);
  form.scrollIntoView({ block: 'nearest' });
  name.focus();
  name.select();
}
let pressed = false; // a finger or the mouse is down
addEventListener('pointerdown', () => { pressed = true; }, true);
for (const kind of ['pointerup', 'pointercancel']) addEventListener(kind, () => { pressed = false; }, true);
/** The other rows stay as they are, or a press on one of them would be lost. */
function leaveForm(m: Own | Shared, line: Row): void {
  if (line.isConnected) line.replaceWith(rowOf(m));
  if (stale) drawUnlessNaming();
  drawFolders(); // it may be a new one
  light();
}
const keyOf = (m: Listed): string => m.all ? JSON.stringify([m.f, m.mode, m.n]) : m.id;
const rowWith = (m: Listed): Row | undefined => m && [...list.querySelectorAll<Row>('.mk')].find((e) => keyOf(e.mark) === keyOf(m));
async function editShared(m: Shared, now: Written, line: Row, byKey?: boolean): Promise<void> {
  const next = { ...m, ...now };
  const all = await change(JSON.stringify({ edit: [{ was: write(m), now: write(next) }] }), '/api/bookmarks', async (why) => {
    await loadBookmarks();
    toast(`${why} Yours isn't saved.`, () => changeShared([next], []), 15_000, 'Save it too');
  });
  if (all) shared = read(all);
  leaveForm(m, line);
  if (win.on && all) drawUnlessNaming();
  const to = rowWith(next) ?? rowWith(m);
  // Unless the keyboard has gone somewhere else meanwhile.
  if (byKey && (document.activeElement === document.body || !document.activeElement)) (to?.querySelector<HTMLElement>('.rn') ?? box).focus({ preventScroll: true });
}

/** `outdated` is told when somebody else was faster. */
async function change<P extends '/api/bookmarks' | '/api/bookmarks/import' | '/api/bookmarks/repeaters' | '/api/guide'>(body: string, path: P, outdated?: (why: string) => Promise<void>): Promise<Api[`POST ${P}`]['answer'] | null> {
  try {
    const reply = await fetch(path, { method: 'POST', headers: { 'content-type': 'application/json' }, body });
    if (reply.ok) return await reply.json() as Api[`POST ${P}`]['answer'];
    if (reply.status === 409 && outdated) return await outdated(await reply.text()), null;
    toast(await reply.text() || 'The station did not accept that.');
  } catch { toast('The station can\'t be reached right now.'); }
  return null;
}
const changeShared = async (add: (Own | Shared)[], remove: (Own | Shared)[]): Promise<boolean> => {
  const all = await change(JSON.stringify({ add: add.map(write), remove: remove.map(write) }), '/api/bookmarks');
  if (all) { shared = read(all); if (win.on) draw(); }
  return !!all;
};

/** Open a bookmark, or tune to a frequency that has no mode, asking for its band if that is another one. */
export function goToMark(m: Goal): void {
  const { f, mode } = m;
  if (here(f)) return !mode ? goTo(f) : available().includes(mode) ? openMark({ f, mode }) : toast(`${mode} can't be read on this station.`);
  const band = station.bands.find((b) => m.f >= b.lo && m.f <= b.hi);
  if (!band) return toast(`No band of this station covers ${mhz(m.f)} MHz.`);
  waiting = m;
  askBand(band);
}
/** Take the receiver to a frequency somebody wrote. */
export const tuneTo = ({ f, mode }: Goal): void => here(f) ? goTo(f, mode) : goToMark({ f, mode });
/** Those used last come first in that order. */
const usedAt = (m: Listed): number => { const at = store.used[`${Math.round(m.f * 1000)} ${m.mode}`]; return at != null && Number.isFinite(at) ? at : 0; };
function use(m: Listed): void {
  store.used[`${Math.round(m.f * 1000)} ${m.mode}`] = Date.now();
  const all = Object.entries(store.used);
  if (all.length > MOST_USED) for (const [key] of all.sort((a, b) => a[1] - b[1]).slice(0, -MOST_USED)) delete store.used[key];
  save();
  goToMark(m);
}
async function remove(m: Own | Shared): Promise<void> {
  if (m.all) { if (await changeShared([], [m])) toast(`Removed ${m.n} for everyone`, () => changeShared([m], [])); return; }
  const i = store.marks.indexOf(m);
  if (i < 0) return draw();
  store.marks.splice(i, 1);
  save(); draw();
  toast(`Removed ${m.n}`, () => { store.marks.splice(i, 0, m); save(); draw(); });
}

// ---------- folders, and scanning one ----------
const allFolders = (): string[] => [...new Set(allMarks().map(folderOf))].filter(Boolean).sort((a, b) => a.localeCompare(b));
/** The strongest signal on it now. */
function signalOn(m: Listed, now = signals()): Signal | null {
  let best: Signal | null = null;
  for (const s of now) if ((Math.abs(s.f - m.f) < .3 || m.f >= s.lo && m.f <= s.hi) && (!best || s.snr > best.snr)) best = s;
  return best;
}
/** Those of a folder on this band that can be heard; what others write is no use to somebody who listens. */
function toScan(which: string): (Own | Shared)[] {
  const can = available().filter((mode) => !reads(mode));
  return allMarks().filter((m) => here(m.f) && (!which || folderOf(m) === which) && can.includes(m.mode));
}
const sending = (which: string) => toScan(which).flatMap((m) => { const s = signalOn(m); return s && modeFor(s) && worth(s) ? [{ ...s, f: m.f, as: m.mode }] : []; });
let scanned = '';
function toggleScan(): void {
  if (scansSome()) setScan(false); else { const which = scanned = folder; setScan(true, () => sending(which)); }
  showScan();
}
function showScan(): void {
  const on = scansSome(), which = on ? scanned : folder, all = station.band ? toScan(which).length : 0;
  scan.setAttribute('aria-pressed', on);
  scan.hidden = !on && !all;
  scan.title = on ? 'Stop scanning' : `Go from one of these to the next, wherever something is sent${which ? `: only “${which}”` : ''}`;
  scans.hidden = !on;
  tools.hidden = !!offered || scan.hidden && allMarks().length < 2;
  const words = !on ? '' : `Scanning ${which ? `“${which}”` : 'all bookmarks'}: ${all} on ${theBand().name}, ${sending(which).length} with a signal now.`;
  if (scans.textContent !== words) scans.textContent = words;
}

// ---------- from a file ----------
/** `say` tells what was done, and takes what undoes it. */
export async function importBookmarks(file: Blob, say: Say = toast): Promise<void> {
  const got = await change(await file.text(), '/api/bookmarks/import');
  if (!got) return;
  const had = new Set(shared.map((m) => JSON.stringify(write(m)))), all = read(got.bookmarks), added = all.filter((m) => !had.has(JSON.stringify(write(m))));
  shared = all;
  if (win.on) draw();
  say(`Added ${got.new} bookmarks.${got.left_out ? ` ${got.left_out} are in modes this station can't receive yet.` : ''}`, added.length ? () => changeShared([], added) : undefined);
}
export async function importGuide(file: Blob, say: Say = toast): Promise<void> {
  const got = await change(await file.text(), '/api/guide');
  if (!got) return;
  guideFor = '';
  if (station.band) loadGuide();
  say(`The guide has ${got.programs} programs. Stations get their names on the waterfall.`);
}
/** `show` puts what is in the file where it can be looked at, and `done` takes it away again. */
export async function importRepeaters(file: Blob, show: (offer: HTMLElement) => void, done: () => void, say: Say = toast): Promise<void> {
  const got = await change(await file.text(), '/api/bookmarks/repeaters');
  if (!got) return;
  show(repeaterOffer(got, async (chosen) => {
    const all = read(chosen), good = await changeShared(all, []);
    if (good) say(chosen.length === 1 ? 'Added 1 repeater.' : `Added ${chosen.length} repeaters.`, () => changeShared([], all));
    return good;
  }, done));
}

const MOST_SHOWN = 200;
function rowOf(m: Listed): Row {
  const e = Object.assign(el('div', 'mk'), { mark: m }), go = el('button');
  go.append(text('span', mhz(m.f)), text('span', m.n), el('small', 'db'), text('small', m.km != null ? `${m.mode}, ${m.km} km` : m.mode, 'md'));
  const more = [!folder && folderOf(m), noteOf(m)].filter(Boolean);
  if (more.length) go.append(text('small', more.join('. '), 'nt'));
  go.append(el('i'));
  go.onclick = () => use(m);
  e.append(go);
  if (!m.guide && (!m.all || mayDo('bookmarks'))) {
    const rn = el('button', 'rn'), pen = svg('svg', { class: 'i', viewBox: '0 0 20 20', 'aria-hidden': 'true' });
    pen.append(svg('path', { d: 'M4 16l.8-3.4L13.4 4 16 6.6 7.4 15.2zM11.5 5.9l2.6 2.6' }));
    rn.append(pen);
    rn.setAttribute('aria-label', `Edit ${m.n}`);
    rn.title = 'Name, folder and note';
    rn.onclick = () => edit(m);
    e.append(rn);
  }
  if (!m.guide && (!m.all || mayDo('bookmarks'))) { const rm = text('button', '×', 'rm'); rm.setAttribute('aria-label', `Remove ${m.n}`); rm.onclick = () => remove(m); e.append(rm); }
  return e;
}
const ORDERS: Record<'f' | 'n' | 'used', (a: Listed, b: Listed) => number> = { f: () => 0, n: (a, b) => a.n.localeCompare(b.n), used: (a, b) => usedAt(b) - usedAt(a) };
function draw(): void {
  stale = false;
  // The keyboard stays where it was, or goes to what is there now.
  const at = document.activeElement, held = at?.closest<Row>('#marks .mk');
  if (!at || !held) return drawAll();
  const button = at.closest('button'), part = [...held.children].findIndex((e) => e === button), nth = [...list.querySelectorAll<Row>('.mk')].indexOf(held);
  drawAll();
  if (held.isConnected) return;
  const line = rowWith(held.mark) ?? [...list.querySelectorAll<Row>('.mk')].at(clamp(nth, 0, Math.max(0, list.querySelectorAll('.mk').length - 1)));
  const all = line ? [...line.querySelectorAll('button')] : [];
  (all[clamp(part, 0, Math.max(0, all.length - 1))] ?? box).focus({ preventScroll: true });
}
function drawFolders(): void {
  const names = allFolders();
  if (!names.includes(folder)) folder = '';
  // It may be open just now.
  if (names.join('\n') !== [...folders.options].slice(1).map((o) => o.value).join('\n') || !folders.options.length) folders.replaceChildren(new Option('All folders', ''), ...names.map((name) => new Option(name, name)));
  folders.value = folder;
  folders.hidden = !names.length;
  showScan();
}
function drawAll(): void {
  drawFolders();
  const by = keysOf(ORDERS).find((name) => name === store.markOrder) ?? 'f';
  order.value = by;
  ask.hidden = !!offered;
  if (offered) {
    if (!offered.isConnected) { list.replaceChildren(offered); foot.hidden = true; }
    return;
  }
  // A frequency is found however it is written.
  const wanted = box.value.trim().toLowerCase(), freqs = readings(wanted).map((c) => c.f), fits = (m: Listed, more: string) => `${m.n} ${mhz(m.f)} ${+m.f.toFixed(2)} ${more}`.toLowerCase().includes(wanted) || freqs.some((f) => Math.abs(f - m.f) < .05);
  const all = allMarks().filter((m) => (!folder || folderOf(m) === folder) && fits(m, `${m.mode} ${folderOf(m)} ${noteOf(m)}`)).sort((a, b) => ORDERS[by](a, b) || a.f - b.f);
  const near = all.filter((m) => here(m.f)), far = all.filter((m) => !here(m.f)), out: HTMLElement[] = [];
  if (near.length) out.push(text('h3', `On ${theBand().name}`), ...near.slice(0, MOST_SHOWN).map(rowOf));
  const on = folder ? [] : guide.filter((m) => here(m.f) && fits(m, m.more));
  if (on.length) out.push(text('h3', 'On shortwave now'), ...on.slice(0, MOST_SHOWN).map(rowOf));
  if (far.length) out.push(text('h3', 'On other bands'), ...far.slice(0, MOST_SHOWN - Math.min(near.length, MOST_SHOWN)).map(rowOf));
  if (all.length > MOST_SHOWN) out.push(text('p', `${all.length - MOST_SHOWN} more. Type part of a name to find them.`));
  if (!out.length) out.push(text('p', freqs.length ? `Nothing is saved on ${mhz(freqs.find((f) => f >= 1000) ?? freqs[0] ?? 0)} MHz.` : wanted ? `Nothing is called “${box.value.trim()}”.` : 'Nothing saved yet. Open a receiver, then All controls and Bookmark.'));
  list.replaceChildren(...out);
  const own = mine().filter((m) => !folder || folderOf(m) === folder);
  foot.replaceChildren();
  if (mayDo('bookmarks')) {
    if (own.length) {
      const share = text('button', folder ? `Share “${folder}”` : 'Share mine');
      share.title = `Give your own${folder ? ' in this folder' : ''} to everyone who listens here`;
      share.onclick = () => shareAll(own);
      foot.append(share);
    }
    if (isOwner()) {
      const more = text('button', 'Bring some in from a file');
      more.onclick = () => openSettings('files');
      foot.append(more);
    } else {
      // A helper has no such page in the settings.
      const show = (e: HTMLElement) => { offered = e; draw(); }, done = () => { offered = null; draw(); };
      const kinds: [name: string, accept: string, take: (file: File) => Promise<void>][] = [['Import from OpenWebRX+', '.json', (f) => importBookmarks(f)], ['Import a repeater list', '.csv,.txt,text/csv', (f) => importRepeaters(f, show, done)]];
      for (const [name, accept, take] of kinds) {
        const load = text('button', name), file = el('input');
        Object.assign(file, { type: 'file', accept, hidden: true });
        file.onchange = () => { const [chosen] = file.files ?? []; if (chosen) take(chosen); file.value = ''; };
        load.onclick = () => file.click();
        foot.append(load, file);
      }
    }
  }
  foot.hidden = !foot.children.length;
  light();
}
async function shareAll(own: Own[]): Promise<void> {
  const had = new Set(shared.map(keyOf)), before = [...store.marks];
  if (!await changeShared(own, [])) return;
  const added = own.map((m): Shared => ({ n: m.n, f: m.f, mode: m.mode, folder: folderOf(m), note: noteOf(m), all: true })).filter((m) => !had.has(keyOf(m)));
  store.marks = store.marks.filter((m) => !own.some((o) => o === m));
  save(); draw();
  toast('Everyone sees them now.', async () => {
    if (added.length && !await changeShared([], added)) return;
    // In their old places, among those that came since.
    store.marks = [...before.filter((m) => own.some((o) => o === m) || store.marks.includes(m)), ...store.marks.filter((m) => !before.includes(m))];
    save(); draw();
  });
}
const STRONG = 40; // dB, a full bar
/** Those with a signal on them right now stand out, with how strong it is. */
function light(): void {
  const now = signals();
  for (const e of list.querySelectorAll<Row>('.mk')) {
    const b = e.querySelector('button');
    if (!b) continue; // it is being edited
    const s = signalOn(e.mark, now), db = b.querySelector('.db')!, /* rowOf() put both there */  words = s ? `${Math.round(s.snr)} dB` : '';
    b.toggleAttribute('data-on', !!s);
    b.title = s ? 'Something is being sent here now' : e.mark.more ?? '';
    if (db.textContent !== words) db.textContent = words;
    b.querySelector('i')!.style.transform = `scaleX(${s ? clamp(s.snr / STRONG, .02, 1) : 0})`;
  }
}
